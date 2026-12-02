//! Source-queue paired policy comparison: independently routed pairs and same-view forced comparisons.
use super::{
    CutWitness, NS_PER_MS, Registration, Witness, check, paired,
    replays::{Cell, CopyAtArrival, Placement, delta},
    setup, source_forced,
};
use kv_crossover::{profile::Profile, router::DecisionForecast, workload::RequestId};
use serde::Serialize;

fn paired_witness(w: &setup::Cell<'_>) -> Witness {
    Witness {
        busy_prompt_tokens: w.b_input,
        rate_bytes_per_second: w.bytes_per_second,
        neighbor_tokens_at_probe: w.neighbor_tokens_at_probe,
        neighbor_tokens_at_busy_end: w.neighbor_tokens_at_b_marker,
        reference_busy_end_ns: w.b_busy_end_ns,
        overlap_category: w.overlap,
        covered_b_cuts: w.covered_b_cuts,
        longest_phase_bound: w.longest_phase_bound,
        budgeted_phase_bound: w.budgeted_phase_bound,
        cuts: w
            .cuts
            .iter()
            .map(|cut| CutWitness {
                cut_blocks: cut.blocks,
                required_idle_link_tick_ns: cut.idle_link_tick_ns,
                witnessed_receipt_by_busy_end_ns: cut.receipt_by_b_marker_ns,
            })
            .collect(),
    }
}

#[derive(Serialize)]
struct ProbeAlternative {
    placement: Placement,
    longest_predicted_ttft_ns: Option<u64>,
    budgeted_predicted_ttft_ns: Option<u64>,
    forced_ttft_ns: Option<u64>,
}

fn prediction(forecast: &DecisionForecast, placement: Placement) -> Option<u64> {
    forecast
        .scores
        .iter()
        .find(|score| {
            score.worker == placement.worker
                && score.action == placement.action
                && score.total_prefix_blocks == placement.prefix_blocks
        })
        .map(|s| s.predicted_ttft_ns)
}

#[derive(Serialize)]
struct CellAudit<'a> {
    source_level: &'a str,
    source_busy_end_ns: u64,
    in_primary_slice: bool,
    probe_id: RequestId,
    neighbor_id: RequestId,
    practical_global_interior_win_under_longest: Option<bool>,
    probe_alternatives: Vec<ProbeAlternative>,
    // Contrast the two chosen placements under the same longest continuation.
    // Actual policy outcomes are in replay and need not match this contrast.
    forced_ttft_change_for_chosen_placements_ns: Option<i128>,
    longest_selected_transfers: Vec<CopyAtArrival>,
    budgeted_selected_transfers: Vec<CopyAtArrival>,
    replay: paired::CellAudit,
}

fn measure<'a>(
    r: &Registration,
    profile: &Profile,
    inputs: &setup::Inputs,
    w: &setup::Cell<'a>,
) -> Result<CellAudit<'a>, String> {
    let feed = inputs.feed(w)?;
    let g = source_forced::mapped_grid(r, &feed);
    let cell = Cell {
        registration: r,
        grid: &g,
        arrivals: &feed.arrivals,
        setup_workers: Some(&feed.setup),
        rate: w.bytes_per_second,
        profile,
        link_forecast: r.comparison.link_forecast()?,
    };
    let mut replay = paired::measure(&cell, paired_witness(w), Some(&w.view))?;
    // Regenerate the forced-cut reference branches in memory rather than
    // consuming an unchecked/stale file.
    let forced = source_forced::measure(&cell, w)?;
    let longest = &replay.longest.run;
    check(
        longest.events == forced.reference.events
            && longest.ledger == forced.reference.ledger
            && longest.decisions == forced.reference.decisions,
        "longest arm differs from the verified forced-study reference",
    )?;
    let i = g.probe_id - 1;
    let longest_forecast = replay.longest.forecasts[i]
        .as_ref()
        .ok_or("missing longest probe forecast")?;
    let budgeted_forecast = replay.budgeted.forecasts[i]
        .as_ref()
        .ok_or("missing budgeted probe forecast")?;
    let probe_alternatives: Vec<_> = forced
        .branches
        .iter()
        .map(|b| ProbeAlternative {
            placement: b.forced,
            longest_predicted_ttft_ns: prediction(longest_forecast, b.forced),
            budgeted_predicted_ttft_ns: prediction(budgeted_forecast, b.forced),
            forced_ttft_ns: b.focal_ttft_ns,
        })
        .collect();
    check(
        probe_alternatives
            .iter()
            .filter(|a| a.longest_predicted_ttft_ns.is_some())
            .count()
            == 3
            && probe_alternatives
                .iter()
                .all(|a| a.budgeted_predicted_ttft_ns.is_some()),
        "probe forecast tables do not cover their registered menus",
    )?;
    let forced_time_for = |p| {
        probe_alternatives
            .iter()
            .find(|a| Some(a.placement) == p)
            .and_then(|a| a.forced_ttft_ns)
    };
    let forced_ttft_change_for_chosen_placements_ns = delta(
        forced_time_for(replay.budgeted.run.decision(g.probe_id).placement),
        forced_time_for(longest.decision(g.probe_id).placement),
    );
    Ok(CellAudit {
        source_level: w.source_level,
        source_busy_end_ns: w.source_busy_end_ns,
        in_primary_slice: inputs.is_primary(w),
        probe_id: feed.probe,
        neighbor_id: feed.neighbor,
        practical_global_interior_win_under_longest: source_forced::practical_global(
            &forced, &cell,
        ),
        probe_alternatives,
        forced_ttft_change_for_chosen_placements_ns,
        longest_selected_transfers: std::mem::take(&mut replay.longest.run.copies),
        budgeted_selected_transfers: std::mem::take(&mut replay.budgeted.run.copies),
        replay,
    })
}

#[derive(Default, Serialize)]
struct ArmCounts {
    probe_on_time: usize,
    continuation_on_time: usize,
    projected_phases: usize,
    max_phases_per_arrival: usize,
}
impl ArmCounts {
    fn add(&mut self, arm: &paired::Arm, on_time: impl Iterator<Item = bool>) {
        for f in arm.forecasts.iter().flatten() {
            self.projected_phases += f.projected_phases;
            self.max_phases_per_arrival = self.max_phases_per_arrival.max(f.projected_phases);
        }
        for (i, met) in on_time.enumerate() {
            if i == 0 {
                self.probe_on_time += usize::from(met);
            } else {
                self.continuation_on_time += usize::from(met);
            }
        }
    }
}

#[derive(Serialize)]
struct Slice {
    metrics: paired::Slice,
    longest_counts: ArmCounts,
    budgeted_counts: ArmCounts,
}
impl Slice {
    fn summarize<'a, 's: 'a>(
        cells: impl Iterator<Item = &'a CellAudit<'s>> + Clone,
        duration: u64,
    ) -> Self {
        let metrics = paired::Slice::from_cells(cells.clone().map(|c| &c.replay), duration);
        let mut longest_counts = ArmCounts::default();
        let mut budgeted_counts = ArmCounts::default();
        for c in cells {
            let pairs = &c.replay.measured;
            longest_counts.add(&c.replay.longest, pairs.iter().map(|p| p.longest.on_time));
            budgeted_counts.add(&c.replay.budgeted, pairs.iter().map(|p| p.budgeted.on_time));
        }
        Self {
            metrics,
            longest_counts,
            budgeted_counts,
        }
    }
}

#[derive(Serialize)]
struct Regime {
    source_level: &'static str,
    overlap: &'static str,
    summary: Slice,
}

pub(super) fn run(r: &Registration, profile: &Profile) -> Result<Vec<u8>, String> {
    let inputs = setup::load()?;
    let cells = inputs
        .witnesses()?
        .iter()
        .map(|w| {
            measure(r, profile, &inputs, w).map_err(|e| {
                format!(
                    "{}, B input {}, rate {}: {e}",
                    w.source_level, w.b_input, w.bytes_per_second
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let [begin, end] = r.grid.measure_ms;
    let duration = (end - begin) * NS_PER_MS;
    let primary_slice = Slice::summarize(cells.iter().filter(|c| c.in_primary_slice), duration);
    let baseline = Slice::summarize(
        cells.iter().filter(|c| c.source_level == "original"),
        duration,
    );
    let grid = Slice::summarize(cells.iter(), duration);
    let verdict = paired::Verdict::evaluate(
        cells.iter().map(|c| &c.replay),
        &primary_slice.metrics,
        &grid.metrics,
        &r.criteria,
    );
    let mut by_level_and_overlap = Vec::new();
    for source_level in ["original", "two_fifths", "four_fifths"] {
        for overlap in ["none", "some", "all"] {
            let summary = Slice::summarize(
                cells.iter().filter(|c| {
                    c.source_level == source_level && c.replay.witness.overlap_category == overlap
                }),
                duration,
            );
            by_level_and_overlap.push(Regime {
                source_level,
                overlap,
                summary,
            });
        }
    }
    #[derive(Serialize)]
    struct Audit<'a> {
        registration_sha256: &'static str,
        stage: &'static str,
        reference_menu: kv_crossover::router::CopyMenu,
        comparison_menu: kv_crossover::router::CopyMenu,
        compute_forecast: kv_crossover::router::ComputeForecast,
        link_forecast: &'a str,
        primary_slice: Slice,
        baseline: Slice,
        grid: Slice,
        by_level_and_overlap: Vec<Regime>,
        verdict: paired::Verdict,
        cells: Vec<CellAudit<'a>>,
    }
    let mut out = serde_json::to_vec(&Audit {
        registration_sha256: setup::REGISTRATION_SHA,
        stage: "source-paired",
        reference_menu: r.comparison.reference_menu,
        comparison_menu: r.comparison.comparison_menu,
        compute_forecast: r.comparison.compute_forecast,
        link_forecast: &r.comparison.link_forecast,
        primary_slice,
        baseline,
        grid,
        by_level_and_overlap,
        verdict,
        cells,
    })
    .map_err(|e| e.to_string())?;
    out.push(b'\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn full_registered_grid_includes_exact_s35_control_and_s37_alternatives() {
        let inputs = setup::load().unwrap();
        let r = toml::from_str(include_str!("../../experiments/overlap-v1.toml")).unwrap();
        let p = &inputs.profile;
        let decode = |bytes: Vec<u8>| serde_json::from_slice::<Value>(&bytes).unwrap();
        let paired = decode(run(&r, p).unwrap());
        let baseline = decode(paired::run(&r, p).unwrap());
        let cells = paired["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 54);
        assert_eq!(paired["primary_slice"]["metrics"]["cells"], 18);
        assert_eq!(paired["grid"]["metrics"]["offered"], 270);
        assert!(
            cells
                .iter()
                .take(18)
                .map(|c| &c["replay"])
                .eq(baseline["cells"].as_array().unwrap())
        );
        assert!(
            cells
                .iter()
                .all(|c| c["probe_alternatives"].as_array().unwrap().len() == 14)
        );
        assert_eq!(
            cells
                .iter()
                .filter(|c| c["practical_global_interior_win_under_longest"] == true)
                .count(),
            7
        );
        // At the highest A load, this cell captures the interior win but
        // independently chooses a different cut at the first continuation.
        let c = cells
            .iter()
            .find(|c| {
                c["source_level"] == "four_fifths"
                    && c["replay"]["witness"]["busy_prompt_tokens"] == 4096
                    && c["replay"]["witness"]["rate_bytes_per_second"] == 402_653_184
            })
            .unwrap();
        let r = &c["replay"];
        assert_eq!(c["probe_id"], 7);
        assert_eq!(c["neighbor_id"], 4);
        let alternatives = c["probe_alternatives"].as_array().unwrap();
        assert_eq!(alternatives[0]["forced_ttft_ns"], 2_113_971_007_u64);
        assert_eq!(alternatives[6]["placement"]["prefix_blocks"], 5);
        assert_eq!(alternatives[6]["forced_ttft_ns"], 1_776_135_788_u64);
        assert_eq!(
            r["measured"][0]["budgeted"]["ttft_ns"],
            alternatives[6]["forced_ttft_ns"]
        );
        assert_eq!(
            r["measured"][1]["budgeted"]["placement"]["prefix_blocks"],
            11
        );
        assert_eq!(r["budgeted"]["drain_received_bytes"], 8 * (64 << 20));
        assert_eq!(r["longest"]["drain_received_bytes"], 12 * (64 << 20));
        assert_eq!(paired["verdict"]["menu_only_verdict"], "useful");
    }
}
