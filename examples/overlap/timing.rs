//! Reconstruct actual dispatch and service from completion events and profile costs.
use super::{Branch, Grid, Placement, Run, TimedEvent, check};
use kv_crossover::{
    BLOCK_TOKENS,
    profile::Profile,
    replay::{Event, Phase, WorkerId},
    workload::{Arrival, RequestId},
};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize)]
pub(super) struct Gaps {
    count: usize,
    p95_ns: Option<u64>,
    max_ns: Option<u64>,
}
fn gap_summary(ticks: &[u64]) -> Gaps {
    let mut gaps: Vec<_> = ticks.windows(2).map(|t| t[1] - t[0]).collect();
    gaps.sort_unstable();
    let count = gaps.len();
    Gaps {
        count,
        p95_ns: (count * 95).div_ceil(100).checked_sub(1).map(|i| gaps[i]),
        max_ns: gaps.last().copied(),
    }
}
pub(super) fn token_ticks(events: &[TimedEvent], id: usize) -> Vec<u64> {
    events
        .iter()
        .filter_map(|(ns, e)| match e {
            Event::WorkDone(_, Phase::Decode(ids)) if ids.contains(&RequestId(id)) => Some(*ns),
            _ => None,
        })
        .collect()
}
pub(super) fn gaps(run: &Run, id: usize, probe_tick: u64) -> Gaps {
    let ticks = token_ticks(&run.events, id);
    gap_summary(&ticks[ticks.partition_point(|t| *t < probe_tick)..])
}

#[derive(Default, Serialize)]
struct ServiceToFirstToken {
    focal_prefill_chunks: usize,
    focal_prefill_ns: u64,
    // These buckets are disjoint; the final decode is counted separately.
    neighbor_only_decode_turns: usize,
    neighbor_only_decode_ns: u64,
    other_decode_ns: u64,
    other_prefill_ns: u64,
    first_decode_batch: Vec<RequestId>,
    first_decode_ns: u64,
}
impl ServiceToFirstToken {
    fn total(&self) -> u64 {
        self.focal_prefill_ns
            + self.neighbor_only_decode_ns
            + self.other_decode_ns
            + self.other_prefill_ns
            + self.first_decode_ns
    }
}

#[derive(Serialize)]
pub(super) struct Timing {
    blocks_ready_ns: u64,
    first_prefill_dispatch_ns: Option<u64>,
    first_token_ns: Option<u64>,
    // B only; reference busy end is a control, not the alternative's dispatch.
    copy_exposed_after_busy_ns: Option<u64>,
    dispatch_wait_after_both_ready_ns: Option<u64>,
    other_prefill_ids_after_busy_before_dispatch: BTreeSet<RequestId>,
    service_to_first_token: Option<ServiceToFirstToken>,
}

pub(super) fn measure(
    run: &Run,
    arrivals: &[Arrival],
    profile: &Profile,
    grid: &Grid,
    focal: Placement,
    ready_ns: u64,
    busy_end: u64,
) -> Result<Timing, String> {
    let at = run.probe_view.observed_at_ns;
    let probe = RequestId(grid.probe_id);
    let neighbor = RequestId(grid.neighbor_id);
    let mut processed = vec![0; arrivals.len() + 1];
    let mut last_phase_end = 0;
    let mut dispatch = None;
    let mut first_token = None;
    let mut other_prefills = BTreeSet::new();
    let mut service = ServiceToFirstToken::default();
    for &(end, ref event) in &run.events {
        let Event::WorkDone(worker, phase) = event else {
            continue;
        };
        if *worker != focal.worker {
            continue;
        }
        let duration = match phase {
            Phase::Prefill { id, new_tokens } => {
                let p = &mut processed[id.0];
                if *p == 0 {
                    *p = run
                        .decision(id.0)
                        .placement
                        .ok_or("prefill for unplaced request")?
                        .prefix_blocks
                        * BLOCK_TOKENS;
                }
                let duration = profile.prefill_ns(*p, *new_tokens)?;
                *p += new_tokens;
                duration
            }
            Phase::Decode(ids) => {
                let mut contexts = Vec::with_capacity(ids.len());
                for id in ids {
                    let p = &mut processed[id.0];
                    // A fully cached prompt has no prefill completions.
                    if *p == 0 {
                        *p = arrivals[id.0 - 1].request.input_length;
                    }
                    contexts.push(*p);
                    *p += 1;
                }
                profile.decode_ns(&contexts)?
            }
        };
        let start = end
            .checked_sub(duration)
            .ok_or("phase cost exceeds completion tick")?;
        check(
            start >= last_phase_end,
            "reconstructed worker phases overlap",
        )?;
        last_phase_end = end;
        match phase {
            Phase::Prefill { id, .. } if *id == probe => {
                dispatch.get_or_insert(start);
                service.focal_prefill_chunks += 1;
                service.focal_prefill_ns += duration;
            }
            Phase::Prefill { id, .. } if dispatch.is_some() => service.other_prefill_ns += duration,
            Phase::Prefill { id, .. } if end > busy_end => {
                other_prefills.insert(*id);
            }
            Phase::Decode(ids) if ids.contains(&probe) => {
                service.first_decode_batch.clone_from(ids);
                service.first_decode_ns = duration;
                first_token = Some(end);
                break;
            }
            Phase::Decode(ids) if dispatch.is_some() && ids == &[neighbor] => {
                service.neighbor_only_decode_turns += 1;
                service.neighbor_only_decode_ns += duration;
            }
            Phase::Decode(_) if dispatch.is_some() => service.other_decode_ns += duration,
            _ => (),
        }
    }
    check(
        first_token.map(|t| t - at) == run.ttft(grid.probe_id),
        "focal first token differs from ledger",
    )?;
    let b = focal.worker == WorkerId::B;
    let eligibility = if b { ready_ns.max(busy_end) } else { ready_ns };
    check(
        dispatch.is_none_or(|t| t >= eligibility),
        "prefill dispatched before required blocks or the B busy end",
    )?;
    if b && ready_ns <= busy_end {
        check(
            dispatch.is_none_or(|t| t == busy_end),
            "covered B cut did not dispatch at the zero-copy busy end",
        )?;
    }
    if let (Some(d), Some(t)) = (dispatch, first_token) {
        check(
            t - d == service.total(),
            "non-contiguous or unaccounted service after focal dispatch",
        )?;
        check(
            processed[probe.0] == arrivals[probe.0 - 1].request.input_length + 1,
            "first decode did not follow full focal prefill",
        )?;
    }
    Ok(Timing {
        blocks_ready_ns: ready_ns,
        first_prefill_dispatch_ns: dispatch,
        first_token_ns: first_token,
        copy_exposed_after_busy_ns: b.then_some(ready_ns.saturating_sub(busy_end)),
        dispatch_wait_after_both_ready_ns: if b {
            dispatch.map(|t| t - eligibility)
        } else {
            None
        },
        other_prefill_ids_after_busy_before_dispatch: if b {
            other_prefills
        } else {
            BTreeSet::new()
        },
        service_to_first_token: first_token.and(dispatch).map(|_| service),
    })
}

pub(super) fn delta(value: Option<u64>, base: Option<u64>) -> Option<i128> {
    value.zip(base).map(|(a, b)| i128::from(a) - i128::from(b))
}

#[derive(Serialize)]
pub(super) struct TimingDelta {
    from_b_cut: usize,
    to_b_cut: usize,
    blocks_ready_change_ns: i128,
    dispatch_change_ns: Option<i128>,
    first_token_change_ns: Option<i128>,
    exposed_copy_change_ns: Option<i128>,
    dispatch_wait_change_ns: Option<i128>,
    focal_prefill_change_ns: Option<i128>,
    neighbor_only_decode_change_ns: Option<i128>,
    other_decode_change_ns: Option<i128>,
    other_prefill_change_ns: Option<i128>,
    first_decode_change_ns: Option<i128>,
    other_prefill_before_dispatch: bool,
    other_decode_or_changed_first_decode: Option<bool>,
}
impl TimingDelta {
    pub(super) fn between(from: &Branch, to: &Branch) -> Self {
        let a = &from.timing;
        let b = &to.timing;
        let service = a
            .service_to_first_token
            .as_ref()
            .zip(b.service_to_first_token.as_ref());
        let change = |f: fn(&ServiceToFirstToken) -> u64| {
            service.map(|(a, b)| i128::from(f(b)) - i128::from(f(a)))
        };
        Self {
            from_b_cut: from.forced.prefix_blocks,
            to_b_cut: to.forced.prefix_blocks,
            blocks_ready_change_ns: i128::from(b.blocks_ready_ns) - i128::from(a.blocks_ready_ns),
            dispatch_change_ns: delta(b.first_prefill_dispatch_ns, a.first_prefill_dispatch_ns),
            first_token_change_ns: delta(b.first_token_ns, a.first_token_ns),
            exposed_copy_change_ns: delta(
                b.copy_exposed_after_busy_ns,
                a.copy_exposed_after_busy_ns,
            ),
            dispatch_wait_change_ns: delta(
                b.dispatch_wait_after_both_ready_ns,
                a.dispatch_wait_after_both_ready_ns,
            ),
            focal_prefill_change_ns: change(|s| s.focal_prefill_ns),
            neighbor_only_decode_change_ns: change(|s| s.neighbor_only_decode_ns),
            other_decode_change_ns: change(|s| s.other_decode_ns),
            other_prefill_change_ns: change(|s| s.other_prefill_ns),
            first_decode_change_ns: change(|s| s.first_decode_ns),
            other_prefill_before_dispatch: !a
                .other_prefill_ids_after_busy_before_dispatch
                .is_empty()
                || !b.other_prefill_ids_after_busy_before_dispatch.is_empty(),
            other_decode_or_changed_first_decode: service.map(|(a, b)| {
                a.first_decode_batch != b.first_decode_batch
                    || a.first_decode_ns != b.first_decode_ns
                    || a.other_decode_ns != 0
                    || b.other_decode_ns != 0
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_summary_keeps_missing_and_uses_nearest_rank() {
        assert_eq!(gap_summary(&[1]).p95_ns, None);
        let mut ticks: Vec<_> = (0..20).collect();
        ticks.extend([28, 48]);
        let gaps = gap_summary(&ticks);
        assert_eq!(
            (gaps.count, gaps.p95_ns, gaps.max_ns),
            (21, Some(9), Some(20))
        );
    }
}
