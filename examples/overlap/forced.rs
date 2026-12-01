//! Replay one intervention at a time; use the reference router everywhere else.
#[path = "timing.rs"]
mod timing;

use super::{
    BLOCK_BYTES, Grid, NS_PER_MS, Registration, check, check_probe, check_warmup, feed,
    replays::{Cell, Gaps, Placement, Run, TimedEvent, delta, gaps, legal_placements, token_ticks},
};
use kv_crossover::{
    profile::Profile,
    replay::{BlockId, Event, Phase, WorkerId},
    router::{Action, RouterView},
    workload::RequestId,
};
use serde::Serialize;
use std::{collections::BTreeSet, num::NonZeroU64};
use timing::{Timing, TimingDelta};

#[derive(Serialize)]
pub(super) struct Branch {
    pub(super) forced: Placement,
    pub(super) run: Run,
    timing: Timing,
    pub(super) focal_ttft_ns: Option<u64>,
    rank_by_ttft: Option<usize>,
    focal_received_bytes: u64,
    // For positive B cuts only; do not confuse idle-link readiness with
    // actual receipt after additional arrivals can launch copies.
    pub(super) idle_link_tick_ns: Option<u64>,
    covered_by_busy_end: Option<bool>,
    neighbor_gaps: Gaps,
    outcomes_vs_reference: Vec<OutcomeDelta>,
}
impl Branch {
    pub(super) fn focal_receipt_ns(&self) -> Option<u64> {
        self.idle_link_tick_ns.map(|_| self.timing.blocks_ready_ns)
    }
}
#[derive(Serialize)]
struct OutcomeDelta {
    id: RequestId,
    ttft_change_ns: Option<i128>,
    reference_on_time: bool,
    branch_on_time: bool,
}
#[derive(Serialize)]
pub(super) struct EndpointComparison {
    fastest_interior_b_cuts: Vec<usize>,
    pub(super) interior_ttft_ns: Option<u64>,
    improvement_vs_local_ns: Option<i128>,
    improvement_vs_longest_ns: Option<i128>,
    strict_win: Option<bool>,
    pub(super) practical_win: Option<bool>,
    fastest_placements: Vec<Placement>,
    fastest_ttft_ns: Option<u64>,
}
fn compare(times: &[(Placement, Option<u64>)], threshold_ns: u64) -> EndpointComparison {
    // The verified menu is A local, B local, then ascending B extensions.
    let b = &times[1..];
    let interior = &b[1..b.len() - 1];
    let interior_ttft_ns = interior.iter().filter_map(|(_, t)| *t).min();
    let fastest_interior_b_cuts = interior
        .iter()
        .filter(|(_, t)| interior_ttft_ns.is_some() && *t == interior_ttft_ns)
        .map(|(p, _)| p.prefix_blocks)
        .collect();
    let improvement_vs_local_ns = delta(b[0].1, interior_ttft_ns);
    let improvement_vs_longest_ns = delta(b[b.len() - 1].1, interior_ttft_ns);
    let gains = improvement_vs_local_ns.zip(improvement_vs_longest_ns);
    let fastest_ttft_ns = times.iter().filter_map(|(_, t)| *t).min();
    EndpointComparison {
        fastest_interior_b_cuts,
        interior_ttft_ns,
        improvement_vs_local_ns,
        improvement_vs_longest_ns,
        strict_win: gains.map(|(a, b)| a > 0 && b > 0),
        practical_win: gains.map(|(a, b)| a.min(b) >= i128::from(threshold_ns)),
        fastest_placements: times
            .iter()
            .filter(|(_, t)| fastest_ttft_ns.is_some() && *t == fastest_ttft_ns)
            .map(|(p, _)| *p)
            .collect(),
        fastest_ttft_ns,
    }
}

#[derive(Serialize)]
pub(super) struct CellAudit {
    busy_prompt_tokens: usize,
    rate_bytes_per_second: NonZeroU64,
    pub(super) reference_busy_end_ns: u64,
    pub(super) neighbor_tokens_at_probe: usize,
    pub(super) neighbor_tokens_at_busy_end: usize,
    pub(super) overlap_category: &'static str,
    pub(super) covered_b_cuts: usize,
    pub(super) verified_reference_placement: Placement,
    pub(super) reference: Run,
    reference_neighbor_gaps: Gaps,
    pub(super) branches: Vec<Branch>,
    adjacent_b_cuts: Vec<TimingDelta>,
    pub(super) comparison: EndpointComparison,
}

fn check_branch(
    reference: &Run,
    branch: &Run,
    probe: usize,
    forced: Placement,
) -> Result<bool, String> {
    check(
        reference.history() == branch.history()
            && reference.probe_view == branch.probe_view
            && reference.decisions[..probe - 1] == branch.decisions[..probe - 1],
        "pre-decision events, view or setup placements differ",
    )?;
    let same = reference.decision(probe).placement == Some(forced);
    if same {
        check(
            reference.events == branch.events
                && reference.ledger == branch.ledger
                && reference.decisions[probe..] == branch.decisions[probe..],
            "forcing the reference choice changed events, ledger or continuation decisions",
        )?;
    } else {
        check(
            reference
                .ledger
                .first_placement_difference(&branch.ledger)?
                == Some((reference.probe_view.observed_at_ns, RequestId(probe))),
            "first placement difference is not the probe",
        )?;
    }
    Ok(same)
}

fn marker(run: &Run, g: &Grid) -> Result<(usize, u64), String> {
    run.after_probe()
        .iter()
        .enumerate()
        .find_map(|(i, (ns, event))| match event {
            Event::WorkDone(WorkerId::B, Phase::Decode(ids))
                if ids == &[RequestId(g.neighbor_id), RequestId(g.busy_id)] =>
            {
                Some((run.history_len + i, *ns))
            }
            _ => None,
        })
        .ok_or_else(|| "missing B busy-end decode of IDs 3 and 5".into())
}

fn receipts(run: &Run, blocks: &[BlockId]) -> Result<Option<u64>, String> {
    // Before the probe no copies exist. First B receipt of each required
    // block belongs to the focal batch: another arrival can join, not resend.
    let mut seen = BTreeSet::new();
    let mut last = None;
    for (ns, event) in run.after_probe() {
        if let Event::BlockReceived(WorkerId::B, block) = event
            && blocks.contains(block)
            && seen.insert(block)
        {
            check(
                &blocks[seen.len() - 1] == block && last.is_none_or(|t| t == *ns),
                "focal prefix did not arrive in order as one batch",
            )?;
            last = Some(*ns);
        }
    }
    check(seen.len() == blocks.len(), "focal batch did not drain")?;
    Ok(last)
}

pub(super) fn measure_cell(
    cell: &Cell<'_>,
    busy_prompt_tokens: usize,
    setup_view: Option<&RouterView>,
) -> Result<CellAudit, String> {
    let r = cell.registration;
    let g = cell.grid;
    let menu = r.comparison.reference_menu;
    let reference = cell.replay(menu, None)?;
    let probe = &cell.arrivals[g.probe_id - 1].request;
    let blocks = BlockId::prompt(probe);
    let view = &reference.probe_view;
    if let Some(witness) = setup_view {
        check(
            view == witness,
            "reference view differs from the setup-only witness",
        )?;
    } else {
        check_probe(g, view, blocks.len())?;
    }
    let probe_tick = view.observed_at_ns;
    let mut emitted = vec![0; cell.arrivals.len() + 1];
    for (_, event) in reference.history() {
        match event {
            Event::WorkDone(_, Phase::Decode(ids)) => ids.iter().for_each(|id| emitted[id.0] += 1),
            Event::Arrival(_) | Event::WorkDone(..) => (),
            other => return Err(format!("unexpected pre-probe event: {other:?}")),
        }
    }
    check_warmup(g, cell.arrivals, &emitted)?;
    let mut runs = Vec::new();
    let mut verified_reference = None;
    for forced in legal_placements(view) {
        let run = cell
            .replay(menu, Some(forced))
            .map_err(|e| format!("{forced:?}: {e}"))?;
        if check_branch(&reference, &run, g.probe_id, forced)? {
            verified_reference = Some(forced);
        }
        runs.push((forced, run));
    }
    let verified_reference_placement =
        verified_reference.ok_or("reference did not accept a verified legal placement")?;
    // The setup controls guarantee A local, B cold, then ascending B transfers.
    let local = &runs[1].1;
    let (busy_event, busy_end) = marker(local, g)?;
    let busy_neighbor_steps = token_ticks(&local.events[..=busy_event], g.neighbor_id).len();
    check(
        probe_tick < busy_end
            && busy_end < cell.arrivals[g.probe_id].request.arrival_ms * NS_PER_MS
            && busy_neighbor_steps < cell.arrivals[g.neighbor_id - 1].request.output_length,
        "busy end does not precede continuation with neighbor still decoding",
    )?;
    let b_work = |(_, e): &&TimedEvent| matches!(e, Event::WorkDone(WorkerId::B, _));
    let busy_work: Vec<_> = local.events[local.history_len..=busy_event]
        .iter()
        .filter(b_work)
        .cloned()
        .collect();
    let mut covered_b_cuts = 0;
    let mut branches = Vec::new();
    for (forced, run) in runs {
        let copied = match forced.action {
            Action::Transfer { prefix_blocks } => &blocks[..prefix_blocks],
            _ => &[],
        };
        let receipt = receipts(&run, copied)?;
        let idle_link_tick_ns = (!copied.is_empty()).then(|| {
            probe_tick
                + (copied.len() as u64 * BLOCK_BYTES * 1_000_000_000).div_ceil(cell.rate.get())
        });
        let covered_by_busy_end = if let (Some(tick), Some(idle)) = (receipt, idle_link_tick_ns) {
            let (branch_marker, branch_end) = marker(&run, g)?;
            // A same-tick block is visible at dispatch even if its published
            // receipt follows the published decode completion in event order.
            let covered = tick <= busy_end;
            check(
                branch_end == busy_end
                    && run.events[run.history_len..=branch_marker]
                        .iter()
                        .filter(b_work)
                        .eq(&busy_work)
                    && covered == (idle <= busy_end)
                    && (!covered || tick == idle),
                &format!(
                    "B cut {} disagrees with setup receipt/busy control",
                    forced.prefix_blocks
                ),
            )?;
            covered_b_cuts += usize::from(covered);
            Some(covered)
        } else {
            None
        };
        let timing = timing::measure(
            &run,
            cell.arrivals,
            cell.profile,
            g,
            forced,
            receipt.unwrap_or(probe_tick),
            busy_end,
        )?;
        let focal_ttft_ns = run.ttft(g.probe_id);
        let neighbor_gaps = gaps(&run, g.neighbor_id, probe_tick);
        let outcomes_vs_reference = cell
            .arrivals
            .iter()
            .filter(|a| a.id.0 > g.probe_id)
            .map(|a| OutcomeDelta {
                id: a.id,
                ttft_change_ns: delta(run.ttft(a.id.0), reference.ttft(a.id.0)),
                reference_on_time: reference.on_time(a.id.0, &r.limits),
                branch_on_time: run.on_time(a.id.0, &r.limits),
            })
            .collect();
        branches.push(Branch {
            forced,
            run,
            timing,
            focal_ttft_ns,
            rank_by_ttft: None,
            focal_received_bytes: copied.len() as u64 * BLOCK_BYTES,
            idle_link_tick_ns,
            covered_by_busy_end,
            neighbor_gaps,
            outcomes_vs_reference,
        });
    }
    let overlap_category = match covered_b_cuts {
        0 => "none",
        n if n == blocks.len() => "all",
        _ => "some",
    };
    let adjacent_b_cuts = branches[1..]
        .windows(2)
        .map(|b| TimingDelta::between(&b[0], &b[1]))
        .collect();
    let times: Vec<_> = branches
        .iter()
        .map(|b| (b.forced, b.focal_ttft_ns))
        .collect();
    for branch in &mut branches {
        branch.rank_by_ttft = branch.focal_ttft_ns.map(|t| {
            1 + times
                .iter()
                .filter(|(_, other)| other.is_some_and(|x| x < t))
                .count()
        });
    }
    let comparison = compare(&times, r.criteria.forced_interior_benefit_ms * NS_PER_MS);
    let reference_neighbor_gaps = gaps(&reference, g.neighbor_id, probe_tick);
    Ok(CellAudit {
        busy_prompt_tokens,
        rate_bytes_per_second: cell.rate,
        reference_busy_end_ns: busy_end,
        neighbor_tokens_at_probe: emitted[g.neighbor_id],
        neighbor_tokens_at_busy_end: busy_neighbor_steps,
        overlap_category,
        covered_b_cuts,
        verified_reference_placement,
        reference,
        reference_neighbor_gaps,
        branches,
        adjacent_b_cuts,
        comparison,
    })
}

pub(super) fn run(r: &Registration, profile: &Profile) -> Result<Vec<u8>, String> {
    let comparison = &r.comparison;
    let link_forecast = comparison.link_forecast()?;
    let mut cells = Vec::new();
    let mut regimes = BTreeSet::new();
    let mut common_setup = None;
    let mut previous_row_end = 0;
    for &busy_prompt_tokens in &r.grid.destination_busy_input_tokens {
        let arrivals = feed(r, busy_prompt_tokens)?;
        let mut row_end = None;
        for &rate in &r.grid.link_bytes_per_second {
            let cell = Cell {
                registration: r,
                grid: &r.grid,
                arrivals: &arrivals,
                setup_workers: None,
                rate,
                profile,
                link_forecast,
            };
            let audit = measure_cell(&cell, busy_prompt_tokens, None)
                .map_err(|e| format!("B input {busy_prompt_tokens}, rate {rate}: {e}"))?;
            let [a, b] = &audit.reference.probe_view.workers;
            let shared = (
                a.clone(),
                b.schedule.activity.clone(),
                b.schedule.turn,
                b.schedule.decode.clone(),
                audit.neighbor_tokens_at_probe,
            );
            check(
                common_setup.get_or_insert_with(|| shared.clone()) == &shared,
                "source or visible neighbor setup changed across grid",
            )?;
            check(
                audit.reference_busy_end_ns == *row_end.get_or_insert(audit.reference_busy_end_ns)
                    && audit.reference_busy_end_ns > previous_row_end,
                "B busy end changed with rate or was not distinct by work",
            )?;
            regimes.insert(audit.overlap_category);
            cells.push(audit);
        }
        previous_row_end = row_end.ok_or("empty busy row")?;
    }
    check(
        regimes.len() == 3
            && cells.len() == comparison.forced_reference_runs
            && cells.iter().map(|c| c.branches.len()).sum::<usize>()
                == comparison.forced_branch_runs,
        "missing registered regime or replay(s)",
    )?;
    #[derive(Serialize)]
    struct Audit {
        registration_sha256: &'static str,
        stage: &'static str,
        cells: Vec<CellAudit>,
    }
    let mut bytes = serde_json::to_vec(&Audit {
        registration_sha256: super::REGISTRATION_SHA,
        stage: "forced",
        cells,
    })
    .map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_keeps_tied_cuts_requires_both_endpoints_and_includes_source() {
        let mut times = vec![(
            Placement {
                worker: WorkerId::A,
                action: Action::Wait,
                prefix_blocks: 3,
            },
            Some(6),
        )];
        times.extend(
            [Some(30), Some(10), Some(10), Some(30)]
                .into_iter()
                .enumerate()
                .map(|(k, ttft)| {
                    (
                        Placement {
                            worker: WorkerId::B,
                            action: if k == 0 {
                                Action::Recompute
                            } else {
                                Action::Transfer { prefix_blocks: k }
                            },
                            prefix_blocks: k,
                        },
                        ttft,
                    )
                }),
        );
        let equal_interiors = compare(&times, 20);
        assert_eq!(equal_interiors.fastest_interior_b_cuts, [1, 2]);
        assert_eq!(equal_interiors.fastest_placements, [times[0].0]);
        assert_eq!(equal_interiors.practical_win, Some(true));
        times[4].1 = Some(10);
        assert_eq!(compare(&times, 20).strict_win, Some(false));
        times[4].1 = None;
        assert_eq!(compare(&times, 20).strict_win, None);
    }

    #[test]
    fn registered_boundary_keeps_b_winner_separate_from_global_winner() {
        let r: Registration =
            toml::from_str(include_str!("../../experiments/overlap-v1.toml")).unwrap();
        let profile = Profile::load(&r.profile, std::path::Path::new(".")).unwrap();
        let arrivals = feed(&r, 1536).unwrap();
        let cell = Cell {
            registration: &r,
            grid: &r.grid,
            arrivals: &arrivals,
            setup_workers: None,
            rate: NonZeroU64::new(536_870_912).unwrap(),
            profile: &profile,
            link_forecast: r.comparison.link_forecast().unwrap(),
        };
        let audit = measure_cell(&cell, 1536, None).unwrap();
        assert_eq!(audit.reference_busy_end_ns, 5_322_929_683);
        assert_eq!(audit.covered_b_cuts, 2);
        assert_eq!(audit.comparison.fastest_interior_b_cuts, [3]);
        assert_eq!(audit.comparison.interior_ttft_ns, Some(1_491_481_619));
        assert_eq!(audit.comparison.fastest_placements[0].worker, WorkerId::A);
        assert_eq!(audit.comparison.fastest_ttft_ns, Some(1_193_236_661));
    }
}
