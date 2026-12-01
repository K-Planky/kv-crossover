//! Closed-loop menu comparison; overlap is assigned by the setup witness, not outcomes.
use super::{
    Criteria, NS_PER_MS, REGISTRATION_SHA, Registration, Witness, check, check_probe, check_warmup,
    feed,
    replays::{Cell, Gaps, Placement, Run, delta, gaps, token_ticks},
    witness_grid,
};
use kv_crossover::{
    ledger::{Outcome, OutcomeStatus},
    profile::Profile,
    replay::WorkerId,
    router::{Action, CopyMenu, DecisionForecast, RouterView},
    workload::RequestId,
};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Arm {
    pub(super) run: Run,
    // One slot per arrival, same order as run.decisions; setup slots are null.
    pub(super) forecasts: Vec<Option<DecisionForecast>>,
    drain_received_bytes: u128,
    neighbor_gaps: Gaps,
    neighbor_status: OutcomeStatus,
}

#[derive(Serialize)]
pub(super) struct Measured {
    placement: Option<Placement>,
    predicted_ttft_ns: Option<u64>,
    ttft_ns: Option<u64>,
    tpot_ns: Option<f64>,
    status: OutcomeStatus,
    pub(super) on_time: bool,
}
impl Arm {
    fn new(mut run: Run, neighbor: usize, probe_tick: u64) -> Result<Self, String> {
        Ok(Self {
            forecasts: std::mem::take(&mut run.forecasts),
            drain_received_bytes: run.ledger.delivered_bytes(),
            neighbor_gaps: gaps(&run, neighbor, probe_tick),
            neighbor_status: outcome(&run, RequestId(neighbor))?.status(),
            run,
        })
    }

    fn measured(&self, id: RequestId, r: &Registration) -> Result<Measured, String> {
        let row = outcome(&self.run, id)?;
        let placement = self.run.decision(id.0).placement;
        let forecast = self.forecasts[id.0 - 1]
            .as_ref()
            .ok_or_else(|| format!("missing forecast for measured ID {}", id.0))?;
        let winner = forecast.winner();
        check(
            placement.map(|p| (p.worker, p.action)) == row.placement()
                && placement.map(|p| (p.worker, p.action, p.prefix_blocks))
                    == winner.map(|w| (w.worker, w.action, w.total_prefix_blocks)),
            &format!("scored and executed placements disagree for ID {}", id.0),
        )?;
        Ok(Measured {
            placement,
            predicted_ttft_ns: winner.map(|w| w.predicted_ttft_ns),
            ttft_ns: row.ttft_ns(),
            tpot_ns: row.tpot_ns(),
            status: row.status(),
            on_time: self.run.on_time(id.0, &r.limits),
        })
    }
}

fn outcome(run: &Run, id: RequestId) -> Result<&Outcome, String> {
    run.ledger
        .outcome(id)
        .ok_or_else(|| format!("missing ledger row for ID {}", id.0))
}

#[derive(Serialize)]
pub(super) struct Pair {
    id: RequestId,
    ttft_change_ns: Option<i128>,
    tpot_change_ns: Option<f64>,
    pub(super) longest: Measured,
    pub(super) budgeted: Measured,
}

#[derive(Serialize)]
struct Fallback {
    id: RequestId,
    arm: CopyMenu,
    projected_phases: usize,
    both_arms: bool,
}

#[derive(Serialize)]
pub(super) struct CellAudit {
    pub(super) witness: Witness,
    first_placement_difference: Option<(u64, RequestId)>,
    budgeted_strict_interior_probe: bool,
    probe_ttft_change_ns: Option<i128>,
    drain_received_bytes_change: i128,
    on_time_gain_ids: Vec<RequestId>,
    on_time_loss_ids: Vec<RequestId>,
    on_time_delta: i64,
    newly_incomplete_ids: Vec<RequestId>,
    neighbor_p95_gap_change_ns: Option<i128>,
    neighbor_max_gap_change_ns: Option<i128>,
    pub(super) measured: Vec<Pair>,
    fallbacks: Vec<Fallback>,
    pub(super) longest: Arm,
    pub(super) budgeted: Arm,
}

pub(super) fn measure(
    cell: &Cell<'_>,
    witness: Witness,
    setup_view: Option<&RouterView>,
) -> Result<CellAudit, String> {
    let r = cell.registration;
    let g = cell.grid;
    let c = &r.comparison;
    let a = cell.replay(c.reference_menu, None)?;
    let b = cell.replay(c.comparison_menu, None)?;
    check(
        a.history() == b.history() && a.probe_view == b.probe_view,
        "paired pre-decision events or probe view differ",
    )?;
    let view = &a.probe_view;
    if let Some(setup_view) = setup_view {
        check(view == setup_view, "paired view differs from setup witness")?;
    } else {
        check_probe(g, view, witness.cuts.len())?;
    }
    let mut emitted = vec![0; cell.arrivals.len() + 1];
    for (id, count) in emitted.iter_mut().enumerate().take(g.probe_id).skip(1) {
        *count = token_ticks(a.history(), id).len();
    }
    check_warmup(g, cell.arrivals, &emitted)?;
    check(
        emitted[g.neighbor_id] == witness.neighbor_tokens_at_probe,
        "paired history does not match the setup witness",
    )?;
    let probe_tick = view.observed_at_ns;
    let first_placement_difference = a.ledger.first_placement_difference(&b.ledger)?;
    let a = Arm::new(a, g.neighbor_id, probe_tick)?;
    let b = Arm::new(b, g.neighbor_id, probe_tick)?;
    let [begin, end] = g.measure_ms.map(|ms| ms * NS_PER_MS);
    let mut measured = Vec::new();
    let mut fallbacks = Vec::new();
    for ((id, _), (other_id, _)) in a
        .run
        .ledger
        .measured_outcomes(begin..end)
        .zip(b.run.ledger.measured_outcomes(begin..end))
    {
        check(id == other_id, "measured IDs differ across arms")?;
        let longest = a.measured(id, r)?;
        let budgeted = b.measured(id, r)?;
        let fa = a.forecasts[id.0 - 1].as_ref().unwrap();
        let fb = b.forecasts[id.0 - 1].as_ref().unwrap();
        for (arm, forecast) in [(c.reference_menu, fa), (c.comparison_menu, fb)] {
            if forecast.fell_back_to_serial {
                fallbacks.push(Fallback {
                    id,
                    arm,
                    projected_phases: forecast.projected_phases,
                    both_arms: fa.fell_back_to_serial && fb.fell_back_to_serial,
                });
            }
        }
        measured.push(Pair {
            id,
            ttft_change_ns: delta(budgeted.ttft_ns, longest.ttft_ns),
            tpot_change_ns: budgeted.tpot_ns.zip(longest.tpot_ns).map(|(b, a)| b - a),
            longest,
            budgeted,
        });
    }
    check(
        measured
            .iter()
            .map(|p| p.id.0)
            .eq(g.probe_id..=cell.arrivals.len()),
        "measured IDs do not match the registered cohort",
    )?;
    let probe = &measured[0];
    let budgeted_strict_interior_probe = probe.budgeted.placement.is_some_and(|p| {
        p.worker == WorkerId::B
            && matches!(p.action, Action::Transfer { prefix_blocks } if (1..witness.cuts.len()).contains(&prefix_blocks))
    });
    let ids = |filter: fn(&Pair) -> bool| -> Vec<_> {
        measured
            .iter()
            .filter(|pair| filter(pair))
            .map(|p| p.id)
            .collect()
    };
    let on_time_gain_ids = ids(|p| !p.longest.on_time && p.budgeted.on_time);
    let on_time_loss_ids = ids(|p| p.longest.on_time && !p.budgeted.on_time);
    Ok(CellAudit {
        witness,
        first_placement_difference,
        budgeted_strict_interior_probe,
        probe_ttft_change_ns: probe.ttft_change_ns,
        drain_received_bytes_change: b.drain_received_bytes as i128
            - a.drain_received_bytes as i128,
        on_time_delta: on_time_gain_ids.len() as i64 - on_time_loss_ids.len() as i64,
        on_time_gain_ids,
        on_time_loss_ids,
        newly_incomplete_ids: ids(|p| {
            p.longest.status == OutcomeStatus::Completed
                && p.budgeted.status != OutcomeStatus::Completed
        }),
        neighbor_p95_gap_change_ns: delta(b.neighbor_gaps.p95_ns, a.neighbor_gaps.p95_ns),
        neighbor_max_gap_change_ns: delta(b.neighbor_gaps.max_ns, a.neighbor_gaps.max_ns),
        measured,
        fallbacks,
        longest: a,
        budgeted: b,
    })
}

#[derive(Default, Serialize)]
struct Cohort {
    on_time: usize,
    goodput_per_second: f64,
    missing_ttft: usize,
    missing_tpot: usize,
    rejections: usize,
    decode_capacity_failures: usize,
    drain_received_bytes: u128,
}
impl Cohort {
    fn count(&mut self, row: &Measured) {
        self.on_time += usize::from(row.on_time);
        self.missing_ttft += usize::from(row.ttft_ns.is_none());
        self.missing_tpot += usize::from(row.tpot_ns.is_none());
        self.rejections += usize::from(row.status == OutcomeStatus::Rejected);
        self.decode_capacity_failures +=
            usize::from(row.status == OutcomeStatus::DecodeCapacityFailure);
    }
}

#[derive(Default, Serialize)]
pub(super) struct Slice {
    cells: usize,
    offered: usize,
    duration_ns: u64,
    strict_interior_probes: usize,
    probe_ttft_wins_ties_losses_missing: [usize; 4],
    // The latency verdict uses the integer sum and total number of cells,
    // not a rounded average or only the subset with observed first tokens.
    probe_pairs_with_ttft: usize,
    probe_ttft_change_sum_ns: i128,
    mean_probe_ttft_change_ns: Option<f64>,
    probe_pairs_with_tpot: usize,
    mean_probe_tpot_change_ns: Option<f64>,
    on_time_gains: usize,
    on_time_losses: usize,
    drain_received_bytes_change: i128,
    longest: Cohort,
    budgeted: Cohort,
}
impl Slice {
    pub(super) fn from_cells<'a>(
        cells: impl Iterator<Item = &'a CellAudit>,
        duration_ns: u64,
    ) -> Self {
        let mut s = Self::default();
        let mut sum_probe_tpot = 0.0;
        for cell in cells {
            s.cells += 1;
            s.offered += cell.measured.len();
            s.strict_interior_probes += usize::from(cell.budgeted_strict_interior_probe);
            let bucket = match cell.probe_ttft_change_ns {
                Some(ns) if ns < 0 => 0,
                Some(0) => 1,
                Some(_) => 2,
                None => 3,
            };
            s.probe_ttft_wins_ties_losses_missing[bucket] += 1;
            if let Some(ns) = cell.probe_ttft_change_ns {
                s.probe_pairs_with_ttft += 1;
                s.probe_ttft_change_sum_ns += ns;
            }
            if let Some(ns) = cell.measured[0].tpot_change_ns {
                s.probe_pairs_with_tpot += 1;
                sum_probe_tpot += ns;
            }
            s.on_time_gains += cell.on_time_gain_ids.len();
            s.on_time_losses += cell.on_time_loss_ids.len();
            s.drain_received_bytes_change += cell.drain_received_bytes_change;
            s.longest.drain_received_bytes += cell.longest.drain_received_bytes;
            s.budgeted.drain_received_bytes += cell.budgeted.drain_received_bytes;
            for pair in &cell.measured {
                s.longest.count(&pair.longest);
                s.budgeted.count(&pair.budgeted);
            }
        }
        s.duration_ns = duration_ns * s.cells as u64;
        let seconds = s.duration_ns as f64 / 1e9;
        s.longest.goodput_per_second = s.longest.on_time as f64 / seconds;
        s.budgeted.goodput_per_second = s.budgeted.on_time as f64 / seconds;
        s.mean_probe_ttft_change_ns = (s.probe_pairs_with_ttft == s.cells)
            .then(|| s.probe_ttft_change_sum_ns as f64 / s.cells as f64);
        s.mean_probe_tpot_change_ns =
            (s.probe_pairs_with_tpot != 0).then(|| sum_probe_tpot / s.probe_pairs_with_tpot as f64);
        s
    }
}

#[derive(Serialize)]
pub(super) struct Verdict {
    strict_interior_in_some: bool,
    partial_mean_ttft_benefit: Option<bool>,
    partial_mean_saved_bytes: bool,
    partial_mean_ttft_within_byte_path_regression: Option<bool>,
    grid_bytes_nonincreasing: bool,
    every_probe_has_first_token: bool,
    every_probe_ttft_within_regression: bool,
    every_cell_on_time_nonregressing: bool,
    no_excess_newly_incomplete_ids: bool,
    every_neighbor_complete_with_gaps: bool,
    every_neighbor_p95_within_regression: bool,
    every_neighbor_max_within_regression: bool,
    exactly_registered_compute_without_fallback: bool,
    latency_path_benefit: Option<bool>,
    byte_path_benefit: Option<bool>,
    menu_only_verdict: &'static str,
}
impl Verdict {
    pub(super) fn evaluate<'a>(
        mut cells: impl Iterator<Item = &'a CellAudit> + Clone,
        some: &Slice,
        grid: &Slice,
        c: &Criteria,
    ) -> Self {
        let ns = |ms| i128::from(ms) * i128::from(NS_PER_MS);
        let n = some.cells as i128;
        let partial_change =
            (some.probe_pairs_with_ttft == some.cells).then_some(some.probe_ttft_change_sum_ns);
        let partial_mean_ttft_benefit =
            partial_change.map(|sum| -sum >= n * ns(c.policy_partial_mean_probe_benefit_ms));
        let partial_mean_saved_bytes =
            -some.drain_received_bytes_change >= n * i128::from(c.policy_partial_mean_saved_bytes);
        let partial_mean_ttft_within_byte_path_regression = partial_change
            .map(|sum| sum <= n * ns(c.policy_byte_path_max_partial_mean_probe_regression_ms));
        let grid_bytes_nonincreasing = grid.drain_received_bytes_change <= 0;
        let latency_path_benefit =
            partial_mean_ttft_benefit.map(|benefit| benefit && grid_bytes_nonincreasing);
        let byte_path_benefit = partial_mean_ttft_within_byte_path_regression
            .map(|within| within && partial_mean_saved_bytes && grid_bytes_nonincreasing);
        let mut v = Self {
            strict_interior_in_some: some.strict_interior_probes != 0,
            partial_mean_ttft_benefit,
            partial_mean_saved_bytes,
            partial_mean_ttft_within_byte_path_regression,
            grid_bytes_nonincreasing,
            every_probe_has_first_token: cells.clone().all(|p| p.probe_ttft_change_ns.is_some()),
            every_probe_ttft_within_regression: cells.clone().all(|p| {
                p.probe_ttft_change_ns
                    .is_some_and(|d| d <= ns(c.max_cell_probe_regression_ms))
            }),
            every_cell_on_time_nonregressing: cells
                .clone()
                .all(|p| p.on_time_delta >= c.min_cell_on_time_delta),
            no_excess_newly_incomplete_ids: cells
                .clone()
                .all(|p| p.newly_incomplete_ids.len() <= c.max_new_incomplete_ids_per_cell),
            every_neighbor_complete_with_gaps: cells.clone().all(|p| {
                [&p.longest, &p.budgeted].into_iter().all(|arm| {
                    arm.neighbor_status == OutcomeStatus::Completed && arm.neighbor_gaps.count > 0
                })
            }),
            every_neighbor_p95_within_regression: cells.clone().all(|p| {
                p.neighbor_p95_gap_change_ns
                    .is_some_and(|d| d <= ns(c.max_cell_neighbor_p95_gap_regression_ms))
            }),
            every_neighbor_max_within_regression: cells.clone().all(|p| {
                p.neighbor_max_gap_change_ns
                    .is_some_and(|d| d <= ns(c.max_cell_neighbor_max_gap_regression_ms))
            }),
            exactly_registered_compute_without_fallback: cells
                .clone()
                .all(|p| p.fallbacks.is_empty()),
            latency_path_benefit,
            byte_path_benefit,
            menu_only_verdict: "not_useful",
        };
        if !v.exactly_registered_compute_without_fallback
            || !v.every_probe_has_first_token
            || cells.any(|p| {
                p.neighbor_p95_gap_change_ns.is_none() || p.neighbor_max_gap_change_ns.is_none()
            })
        {
            v.menu_only_verdict = "inconclusive";
        } else if v.strict_interior_in_some
            && (latency_path_benefit == Some(true) || byte_path_benefit == Some(true))
            && v.every_probe_ttft_within_regression
            && v.every_cell_on_time_nonregressing
            && v.no_excess_newly_incomplete_ids
            && v.every_neighbor_complete_with_gaps
            && v.every_neighbor_p95_within_regression
            && v.every_neighbor_max_within_regression
        {
            v.menu_only_verdict = "useful";
        }
        v
    }
}

fn measure_grid(r: &Registration, profile: &Profile) -> Result<Vec<CellAudit>, String> {
    let link_forecast = r.comparison.link_forecast()?;
    let mut cells = Vec::new();
    for witness in witness_grid(r, profile)? {
        let busy_prompt_tokens = witness.busy_prompt_tokens;
        let rate = witness.rate_bytes_per_second;
        let arrivals = feed(r, busy_prompt_tokens)?;
        let cell = Cell {
            registration: r,
            grid: &r.grid,
            arrivals: &arrivals,
            setup_workers: None,
            rate,
            profile,
            link_forecast,
        };
        cells.push(
            measure(&cell, witness, None)
                .map_err(|e| format!("B input {busy_prompt_tokens}, rate {rate}: {e}"))?,
        );
    }
    Ok(cells)
}

pub(super) fn run(r: &Registration, profile: &Profile) -> Result<Vec<u8>, String> {
    let cells = measure_grid(r, profile)?;
    let [begin, end] = r.grid.measure_ms;
    let duration = (end - begin) * NS_PER_MS;
    let slice = |label| {
        Slice::from_cells(
            cells.iter().filter(|p| p.witness.overlap_category == label),
            duration,
        )
    };
    let (none, some, all) = (slice("none"), slice("some"), slice("all"));
    let grid = Slice::from_cells(cells.iter(), duration);
    let verdict = Verdict::evaluate(cells.iter(), &some, &grid, &r.criteria);
    #[derive(Serialize)]
    struct Audit<'a> {
        registration_sha256: &'static str,
        stage: &'static str,
        reference_menu: CopyMenu,
        comparison_menu: CopyMenu,
        compute_forecast: kv_crossover::router::ComputeForecast,
        link_forecast: &'a str,
        none: Slice,
        some: Slice,
        all: Slice,
        grid: Slice,
        verdict: Verdict,
        cells: Vec<CellAudit>,
    }
    let mut bytes = serde_json::to_vec(&Audit {
        registration_sha256: REGISTRATION_SHA,
        stage: "paired",
        reference_menu: r.comparison.reference_menu,
        comparison_menu: r.comparison.comparison_menu,
        compute_forecast: r.comparison.compute_forecast,
        link_forecast: &r.comparison.link_forecast,
        none,
        some,
        all,
        grid,
        verdict,
        cells,
    })
    .map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn registered() -> (Registration, Profile) {
        let r: Registration =
            toml::from_str(include_str!("../../experiments/overlap-v1.toml")).unwrap();
        let p = Profile::load(&r.profile, Path::new(".")).unwrap();
        (r, p)
    }

    #[test]
    fn registered_grid_executes_both_menus_even_when_all_decisions_tie() {
        let (r, p) = registered();
        let cells = measure_grid(&r, &p).unwrap();
        assert_eq!(cells.len(), 18);
        for cell in &cells {
            assert_eq!(cell.measured.len(), 5);
            assert_eq!(cell.longest.forecasts[5].as_ref().unwrap().scores.len(), 3);
            assert_eq!(
                cell.budgeted.forecasts[5].as_ref().unwrap().scores.len(),
                14
            );
            assert_eq!(cell.first_placement_difference, None);
            assert_eq!(cell.longest.run.events, cell.budgeted.run.events);
            assert!(cell.fallbacks.is_empty());
        }
        let grid = Slice::from_cells(cells.iter(), 2_500_000_000);
        assert_eq!(grid.probe_ttft_wins_ties_losses_missing, [0, 18, 0, 0]);
        assert_eq!(grid.longest.on_time, 81);
        assert_eq!(grid.budgeted.on_time, 81);
        assert_eq!(grid.longest.drain_received_bytes, 9 * 768 * (1 << 20));
        assert_eq!(grid.drain_received_bytes_change, 0);
    }

    #[test]
    fn verdict_uses_inclusive_bounds_and_checks_cells_outside_primary_slice() {
        let (r, p) = registered();
        let mut cells = measure_grid(&r, &p).unwrap();
        cells.retain(|c| {
            c.witness.busy_prompt_tokens == 128
                && matches!(
                    c.witness.rate_bytes_per_second.get(),
                    402_653_184 | 13_421_772_800
                )
        });
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].witness.overlap_category, "none");
        assert_eq!(cells[1].witness.overlap_category, "some");
        let verdict = |cells: &[CellAudit]| {
            let some = Slice::from_cells(cells.iter().skip(1), 2_500_000_000);
            let grid = Slice::from_cells(cells.iter(), 2_500_000_000);
            Verdict::evaluate(cells.iter(), &some, &grid, &r.criteria)
        };
        assert_eq!(verdict(&cells).menu_only_verdict, "not_useful");
        cells[1].budgeted_strict_interior_probe = true;
        cells[1].probe_ttft_change_ns = Some(-20_000_000);
        cells[0].probe_ttft_change_ns = Some(20_000_000);
        assert_eq!(verdict(&cells).menu_only_verdict, "useful");
        cells[1].probe_ttft_change_ns = Some(-19_999_999);
        assert_eq!(verdict(&cells).menu_only_verdict, "not_useful");
        cells[1].probe_ttft_change_ns = Some(5_000_000);
        cells[1].drain_received_bytes_change = -67_108_864;
        cells[0].drain_received_bytes_change = 67_108_864;
        cells[0].neighbor_p95_gap_change_ns = Some(5_000_000);
        cells[0].neighbor_max_gap_change_ns = Some(25_000_000);
        assert_eq!(verdict(&cells).menu_only_verdict, "useful");
        cells[0].neighbor_max_gap_change_ns = Some(25_000_001);
        assert_eq!(verdict(&cells).menu_only_verdict, "not_useful");
        cells[0].neighbor_max_gap_change_ns = Some(25_000_000);
        // A loss outside the primary slice cannot be hidden by a gain inside it.
        cells[0].on_time_delta = -1;
        cells[1].on_time_delta = 1;
        assert_eq!(verdict(&cells).menu_only_verdict, "not_useful");
        cells[0].on_time_delta = 0;
        cells[0].fallbacks.push(Fallback {
            id: RequestId(10),
            arm: CopyMenu::Budgeted,
            projected_phases: 4096,
            both_arms: false,
        });
        assert_eq!(verdict(&cells).menu_only_verdict, "inconclusive");
        cells[0].fallbacks.clear();
        cells[0].neighbor_max_gap_change_ns = None;
        assert_eq!(verdict(&cells).menu_only_verdict, "inconclusive");
        cells[0].neighbor_max_gap_change_ns = Some(25_000_000);
        cells[1].probe_ttft_change_ns = None;
        assert_eq!(verdict(&cells).latency_path_benefit, None);
        assert_eq!(verdict(&cells).menu_only_verdict, "inconclusive");
    }
}
