//! Source-queue forced-cut comparison: reuse the destination-overlap forced-cut
//! intervention on the setup-qualified source ladder.
use super::{
    Registration, check, forced,
    replays::{Cell, CopyAtArrival, Placement, Run, delta},
    setup,
};
use kv_crossover::{
    ledger::OutcomeStatus,
    profile::Profile,
    replay::{BlockId, Event, WorkerId},
    workload::RequestId,
};
use serde::Serialize;

#[derive(Serialize)]
struct FocalBatch {
    idle_tick_ns: u64,
    receipt_tick_ns: u64,
    delay_vs_idle_ns: u64,
    // A later arrival can both join the focal batch and start a different batch.
    // These IDs start new physical bytes before the focal receipt, not just join.
    competing_start_ids: Vec<RequestId>,
}

#[derive(Serialize)]
struct Outcomes<'a> {
    focal_status: OutcomeStatus,
    focal_tpot_ns: Option<f64>,
    focal_on_time: bool,
    on_time_continuation_ids: Vec<RequestId>,
    selected_transfers: &'a [CopyAtArrival],
    focal_batch: Option<FocalBatch>,
}
impl<'a> Outcomes<'a> {
    fn from_run(
        run: &'a Run,
        cell: &Cell<'_>,
        matched_branch: &forced::Branch,
    ) -> Result<Self, String> {
        let probe = RequestId(cell.grid.probe_id);
        let outcome = run.ledger.outcome(probe).ok_or("missing focal outcome")?;
        let focal_batch = match (
            matched_branch.idle_link_tick_ns,
            matched_branch.focal_receipt_ns(),
        ) {
            (Some(idle), Some(receipt)) => {
                let blocks = BlockId::prompt(&cell.arrivals[probe.0 - 1].request);
                let (index, tick) = run
                    .events
                    .iter()
                    .enumerate()
                    .find_map(|(i, (at, event))| match event {
                        Event::BlockReceived(WorkerId::B, block)
                            if Some(block) == blocks.first() =>
                        {
                            Some((i, *at))
                        }
                        _ => None,
                    })
                    .ok_or("missing first block of the focal batch")?;
                check(tick == receipt, "focal receipt disagrees with batch event")?;
                let competing_start_ids = run
                    .copies
                    .iter()
                    .filter(|copy| {
                        copy.id.0 > probe.0
                            && copy.new_bytes > 0
                            && run.events[..index]
                                .iter()
                                .any(|(_, event)| *event == Event::Arrival(copy.id))
                    })
                    .map(|copy| copy.id)
                    .collect::<Vec<_>>();
                let delay = receipt
                    .checked_sub(idle)
                    .ok_or("receipt earlier than idle link")?;
                check(
                    delay == 0 || !competing_start_ids.is_empty(),
                    "receipt delayed without a competing batch",
                )?;
                Some(FocalBatch {
                    idle_tick_ns: idle,
                    receipt_tick_ns: receipt,
                    delay_vs_idle_ns: delay,
                    competing_start_ids,
                })
            }
            (None, None) => None,
            _ => return Err("incomplete focal batch timing".into()),
        };
        check(
            run.copies
                .iter()
                .map(|c| u128::from(c.new_bytes))
                .sum::<u128>()
                == run.ledger.delivered_bytes(),
            "selected new bytes differ from physical receipts through drain",
        )?;
        Ok(Self {
            focal_status: outcome.status(),
            focal_tpot_ns: outcome.tpot_ns(),
            focal_on_time: run.on_time(probe.0, &cell.registration.limits),
            on_time_continuation_ids: cell.arrivals[probe.0..]
                .iter()
                .filter(|a| run.on_time(a.id.0, &cell.registration.limits))
                .map(|a| a.id)
                .collect(),
            selected_transfers: &run.copies,
            focal_batch,
        })
    }
}

#[derive(Serialize)]
struct ForcedOutcomes<'a> {
    forced: Placement,
    #[serde(flatten)]
    observed: Outcomes<'a>,
}

pub(super) fn practical_global(audit: &forced::CellAudit, cell: &Cell<'_>) -> Option<bool> {
    global_practical(
        audit.comparison.practical_win,
        improvement_vs_a12(audit),
        cell.registration.criteria.forced_interior_benefit_ms * super::NS_PER_MS,
    )
}

fn improvement_vs_a12(audit: &forced::CellAudit) -> Option<i128> {
    delta(
        audit.branches[0].focal_ttft_ns,
        audit.comparison.interior_ttft_ns,
    )
}

fn global_practical(
    b_only: Option<bool>,
    a_gain_ns: Option<i128>,
    threshold_ns: u64,
) -> Option<bool> {
    b_only
        .zip(a_gain_ns)
        .map(|(b, a)| b && a >= i128::from(threshold_ns))
}

#[derive(Serialize)]
struct Summary<'a> {
    improvement_vs_a12_ns: Option<i128>,
    practical_global_interior_win: Option<bool>,
    reference_outcome: Outcomes<'a>,
    branch_outcomes: Vec<ForcedOutcomes<'a>>,
}

fn summarize<'a>(audit: &'a forced::CellAudit, cell: &Cell<'_>) -> Result<Summary<'a>, String> {
    let reference_branch = audit
        .branches
        .iter()
        .find(|b| b.forced == audit.verified_reference_placement)
        .ok_or("missing verified reference branch")?;
    Ok(Summary {
        improvement_vs_a12_ns: improvement_vs_a12(audit),
        practical_global_interior_win: practical_global(audit, cell),
        reference_outcome: Outcomes::from_run(&audit.reference, cell, reference_branch)?,
        branch_outcomes: audit
            .branches
            .iter()
            .map(|b| {
                Ok(ForcedOutcomes {
                    forced: b.forced,
                    observed: Outcomes::from_run(&b.run, cell, b)?,
                })
            })
            .collect::<Result<_, String>>()?,
    })
}

fn check_controls(audit: &forced::CellAudit, witness: &setup::Cell<'_>) -> Result<(), String> {
    check(
        audit.reference_busy_end_ns == witness.b_busy_end_ns
            && audit.neighbor_tokens_at_probe == witness.neighbor_tokens_at_probe
            && audit.neighbor_tokens_at_busy_end == witness.neighbor_tokens_at_b_marker
            && audit.overlap_category == witness.overlap
            && audit.covered_b_cuts == witness.covered_b_cuts
            && audit.branches.len() == witness.cuts.len() + 2,
        "B setup markers, coverage or branch count differ from witness",
    )?;
    check(
        audit.branches[1]
            .run
            .events
            .iter()
            .filter_map(|(at, event)| match event {
                Event::WorkDone(WorkerId::B, phase) if *at <= witness.b_busy_end_ns => {
                    Some((*at, phase))
                }
                _ => None,
            })
            .eq(witness
                .b_work_through_marker
                .iter()
                .map(|(at, phase)| (*at, phase))),
        "B/0 ordered work through marker differs from witness",
    )?;
    for (branch, cut) in audit.branches[2..].iter().zip(&witness.cuts) {
        check(
            branch.forced.prefix_blocks == cut.blocks
                && branch.idle_link_tick_ns == Some(cut.idle_link_tick_ns)
                && branch
                    .focal_receipt_ns()
                    .filter(|&t| t <= witness.b_busy_end_ns)
                    == cut.receipt_by_b_marker_ns,
            &format!("B/{} disagrees with setup receipt witness", cut.blocks),
        )?;
    }
    Ok(())
}

pub(super) fn mapped_grid(r: &Registration, f: &setup::Feed) -> super::Grid {
    let mut g = r.grid.clone();
    g.probe_id = f.probe.0;
    g.source_busy_id = f.source_blocker.0;
    g.busy_id = f.b_blocker.0;
    g.neighbor_id = f.neighbor.0;
    g
}

pub(super) fn measure(
    cell: &Cell<'_>,
    witness: &setup::Cell<'_>,
) -> Result<forced::CellAudit, String> {
    let audit = forced::measure_cell(cell, witness.b_input, Some(&witness.view))?;
    check_controls(&audit, witness)?;
    Ok(audit)
}

pub(super) fn run(r: &Registration, profile: &Profile) -> Result<Vec<u8>, String> {
    let inputs = setup::load()?;
    let mut out = format!(
        "{{\"registration_sha256\":\"{}\",\"stage\":\"source-forced\",\"cells\":[",
        setup::REGISTRATION_SHA,
    )
    .into_bytes();
    #[derive(Serialize)]
    struct CellAudit<'a> {
        source_level: &'a str,
        source_busy_end_ns: u64,
        probe_id: usize,
        neighbor_id: usize,
        comparison_and_outcomes: Summary<'a>,
        replay: &'a forced::CellAudit,
    }
    for (index, witness) in inputs.witnesses()?.into_iter().enumerate() {
        let mut measure = || -> Result<(), String> {
            let f = inputs.feed(&witness)?;
            let g = mapped_grid(r, &f);
            let cell = Cell {
                registration: r,
                grid: &g,
                arrivals: &f.arrivals,
                setup_workers: Some(&f.setup),
                rate: witness.bytes_per_second,
                profile,
                link_forecast: r.comparison.link_forecast()?,
            };
            let audit = self::measure(&cell, &witness)?;
            // Reuse the complete destination-overlap forced-cut schema so the
            // original level can be extracted and directly compared without
            // filtering events or IDs.
            let summary = summarize(&audit, &cell)?;
            if index > 0 {
                out.push(b',');
            }
            serde_json::to_writer(
                &mut out,
                &CellAudit {
                    source_level: witness.source_level,
                    source_busy_end_ns: witness.source_busy_end_ns,
                    probe_id: g.probe_id,
                    neighbor_id: g.neighbor_id,
                    comparison_and_outcomes: summary,
                    replay: &audit,
                },
            )
            .map_err(|e| e.to_string())
        };
        measure().map_err(|e| {
            format!(
                "{}, B input {}, rate {}: {e}",
                witness.source_level, witness.b_input, witness.bytes_per_second
            )
        })?;
    }
    out.extend_from_slice(b"]}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practical_global_requires_all_three_margins_at_tick_resolution() {
        assert_eq!(global_practical(Some(true), Some(20), 20), Some(true));
        assert_eq!(global_practical(Some(true), Some(19), 20), Some(false));
        assert_eq!(global_practical(Some(true), Some(0), 20), Some(false));
        assert_eq!(global_practical(Some(false), Some(30), 20), Some(false));
        assert_eq!(global_practical(Some(false), None, 20), None);
        assert_eq!(global_practical(None, Some(30), 20), None);
    }

    #[test]
    fn upper_source_level_can_cross_over_and_continuation_can_add_traffic() {
        let r: Registration =
            toml::from_str(include_str!("../../experiments/overlap-v1.toml")).unwrap();
        let inputs = setup::load().unwrap();
        let witnesses = inputs.witnesses().unwrap();
        let w = witnesses
            .iter()
            .find(|w| {
                w.source_level == "four_fifths"
                    && w.b_input == 1536
                    && w.bytes_per_second.get() == 402_653_184
            })
            .unwrap();
        let f = inputs.feed(w).unwrap();
        let g = mapped_grid(&r, &f);
        assert_eq!((g.probe_id, g.neighbor_id), (7, 4));
        let cell = Cell {
            registration: &r,
            grid: &g,
            arrivals: &f.arrivals,
            setup_workers: Some(&f.setup),
            rate: w.bytes_per_second,
            profile: &inputs.profile,
            link_forecast: r.comparison.link_forecast().unwrap(),
        };
        let audit = forced::measure_cell(&cell, w.b_input, Some(&w.view)).unwrap();
        check_controls(&audit, w).unwrap();
        let s = summarize(&audit, &cell).unwrap();
        assert_eq!(s.practical_global_interior_win, Some(true));
        assert_eq!(s.improvement_vs_a12_ns, Some(555_528_487));
        assert_eq!(audit.branches[3].focal_ttft_ns, Some(1_558_442_520));
        assert!(!s.branch_outcomes[3].observed.focal_on_time);
        let b8 = &s.branch_outcomes[9].observed;
        let batch = b8.focal_batch.as_ref().unwrap();
        assert_eq!(batch.receipt_tick_ns, 6_416_666_667);
        assert_eq!(batch.delay_vs_idle_ns, 83_333_333);
        assert_eq!(batch.competing_start_ids, [RequestId(8)]);
        assert_eq!(
            b8.selected_transfers[1].new_bytes,
            4 * super::super::BLOCK_BYTES
        );
        assert_eq!(b8.selected_transfers[1].joined.len(), 1);
        let b12 = &s.branch_outcomes[13].observed;
        assert_eq!(b12.selected_transfers[1].new_bytes, 0);
        assert_eq!(b12.selected_transfers[1].joined.len(), 1);
        assert!(
            b12.focal_batch
                .as_ref()
                .unwrap()
                .competing_start_ids
                .is_empty()
        );
    }
}
