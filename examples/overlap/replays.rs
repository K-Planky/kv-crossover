//! Shared execution and event analysis for the overlap audits.
use super::{BLOCK_BYTES, BLOCK_TOKENS, Grid, NS_PER_MS, Registration, check, setup_placement};
use kv_crossover::{
    ledger::Ledger,
    profile::Profile,
    replay::{BlockId, Event, Phase, Replay, WorkerId},
    router::{Action, CopyForecast, CopyMenu, DecisionForecast, RouterView},
    workload::{Arrival, RequestId},
};
use serde::Serialize;
use std::num::NonZeroU64;

pub(super) type TimedEvent = (u64, Event);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Placement {
    pub(super) worker: WorkerId,
    pub(super) action: Action,
    pub(super) prefix_blocks: usize,
}
impl Placement {
    fn local(view: &RouterView, worker: WorkerId, action: Action) -> Self {
        Self {
            worker,
            action,
            prefix_blocks: view.workers[worker as usize].cached_tokens / BLOCK_TOKENS,
        }
    }
}

pub(super) fn legal_placements(view: &RouterView) -> Vec<Placement> {
    let mut placements = Vec::new();
    for worker in [WorkerId::A, WorkerId::B] {
        let w = &view.workers[worker as usize];
        if w.can_admit_local {
            placements.push(Placement::local(
                view,
                worker,
                if w.cached_tokens > 0 {
                    Action::Wait
                } else {
                    Action::Recompute
                },
            ));
        }
        placements.extend(w.copy_plans(CopyMenu::Budgeted).iter().map(|p| Placement {
            worker,
            action: Action::Transfer {
                prefix_blocks: p.prefix_blocks,
            },
            prefix_blocks: p.prefix_blocks,
        }));
    }
    placements
}

#[derive(PartialEq, Eq, Serialize)]
pub(super) struct Decision {
    id: RequestId,
    pub(super) placement: Option<Placement>,
    // Absent for setup and a forced probe, which do not invoke the scorer.
    projected_phases: Option<usize>,
    fell_back_to_serial: Option<bool>,
}
#[derive(Serialize)]
pub(super) struct JoinedBatch {
    destination: WorkerId,
    blocks: Vec<BlockId>,
    remaining_bytes: u64,
}

#[derive(Serialize)]
pub(super) struct CopyAtArrival {
    pub(super) id: RequestId,
    at_ns: u64,
    destination: WorkerId,
    pub(super) new_bytes: u64,
    pub(super) joined: Vec<JoinedBatch>,
}

#[derive(Serialize)]
pub(super) struct Run {
    pub(super) decisions: Vec<Decision>,
    pub(super) ledger: Ledger,
    pub(super) events: Vec<TimedEvent>,
    #[serde(skip)]
    pub(super) forecasts: Vec<Option<DecisionForecast>>,
    #[serde(skip)]
    pub(super) probe_view: RouterView,
    #[serde(skip)]
    pub(super) history_len: usize,
    #[serde(skip)]
    pub(super) copies: Vec<CopyAtArrival>,
}
impl Run {
    pub(super) fn history(&self) -> &[TimedEvent] {
        &self.events[..self.history_len]
    }
    pub(super) fn after_probe(&self) -> &[TimedEvent] {
        &self.events[self.history_len..]
    }
    pub(super) fn decision(&self, id: usize) -> &Decision {
        &self.decisions[id - 1]
    }
    pub(super) fn on_time(&self, id: usize, limits: &super::Limits) -> bool {
        self.ledger.outcome(RequestId(id)).is_some_and(|row| {
            row.on_time(
                limits.ttft_target_ms * NS_PER_MS,
                limits.tpot_target_ms * NS_PER_MS,
            )
        })
    }
    pub(super) fn ttft(&self, id: usize) -> Option<u64> {
        self.ledger
            .outcome(RequestId(id))
            .and_then(|row| row.ttft_ns())
    }
}

pub(super) struct Cell<'a> {
    pub(super) registration: &'a Registration,
    pub(super) grid: &'a Grid,
    pub(super) arrivals: &'a [Arrival],
    // Source-queue runs use the setup witness's ID-mapped feed and workers.
    pub(super) setup_workers: Option<&'a [WorkerId]>,
    pub(super) rate: NonZeroU64,
    pub(super) profile: &'a Profile,
    pub(super) link_forecast: CopyForecast,
}
impl Cell<'_> {
    pub(super) fn replay(&self, menu: CopyMenu, force: Option<Placement>) -> Result<Run, String> {
        let r = self.registration;
        let g = self.grid;
        let reference = &r.comparison;
        let mut copies = Vec::new();
        let mut decisions = Vec::new();
        let mut events = Vec::new();
        let mut forecasts = Vec::new();
        let mut probe_view = None;
        // In forced runs the override uses the wider feasibility view, but
        // the reference menu still owns ledger diagnostics and continuation.
        let ledger = Ledger::drain_observed_with_menu(
            Replay::new(
                self.arrivals.to_vec(),
                self.rate,
                self.profile,
                r.limits.kv_bytes_each,
            )?,
            menu,
            |id, view| {
                check(
                    id.0 == decisions.len() + 1,
                    "registered arrival order changed",
                )?;
                let mut scored = None;
                if id.0 == g.probe_id {
                    probe_view = Some(view.clone());
                }
                let placement = if id.0 < g.probe_id {
                    let (worker, action) = if let Some(workers) = self.setup_workers {
                        let worker = *workers.get(id.0 - 1).ok_or("missing mapped setup worker")?;
                        let action = if view.workers[worker as usize].cached_tokens > 0 {
                            Action::Wait
                        } else {
                            Action::Recompute
                        };
                        (worker, action)
                    } else {
                        setup_placement(r, id, view)?
                    };
                    Some(Placement::local(view, worker, action))
                } else if let Some(forced) = force.filter(|_| id.0 == g.probe_id) {
                    check(
                        legal_placements(view).contains(&forced),
                        &format!("illegal forced placement {forced:?}"),
                    )?;
                    Some(forced)
                } else {
                    let forecast = view.forecast_actions(
                        self.profile,
                        menu,
                        self.link_forecast,
                        reference.compute_forecast,
                    )?;
                    let winner = forecast.winner().map(|s| Placement {
                        worker: s.worker,
                        action: s.action,
                        prefix_blocks: s.total_prefix_blocks,
                    });
                    scored = Some(forecast);
                    winner
                };
                if let Some(Placement {
                    worker,
                    action: Action::Transfer { prefix_blocks },
                    ..
                }) = placement
                {
                    let plan = view.workers[worker as usize]
                        .copy_plans(CopyMenu::Budgeted)
                        .iter()
                        .find(|p| p.prefix_blocks == prefix_blocks)
                        .ok_or("selected transfer missing from arrival view")?;
                    copies.push(CopyAtArrival {
                        id,
                        at_ns: view.observed_at_ns,
                        destination: worker,
                        new_bytes: plan.new_bytes,
                        joined: plan
                            .joined_batches
                            .iter()
                            .map(|&i| {
                                let batch = &view.transfers[i];
                                JoinedBatch {
                                    destination: batch.destination,
                                    blocks: batch.blocks.clone(),
                                    remaining_bytes: batch.remaining_bytes,
                                }
                            })
                            .collect(),
                    });
                }
                decisions.push(Decision {
                    id,
                    placement,
                    projected_phases: scored.as_ref().map(|f| f.projected_phases),
                    fell_back_to_serial: scored.as_ref().map(|f| f.fell_back_to_serial),
                });
                forecasts.push(scored);
                Ok(placement.map(|p| (p.worker, p.action)))
            },
            |at, event| events.push((at, event.clone())),
        )?;
        let history_len = events
            .iter()
            .position(|(_, event)| *event == Event::Arrival(RequestId(g.probe_id)))
            .ok_or("missing probe arrival")?
            + 1;
        check(
            decisions.len() == self.arrivals.len(),
            "missing registered arrival(s) at drain",
        )?;
        let bytes = events
            .iter()
            .filter(|(_, e)| matches!(e, Event::BlockReceived(..)))
            .count() as u128
            * u128::from(BLOCK_BYTES);
        check(
            bytes == ledger.delivered_bytes(),
            "receipt bytes do not match ledger",
        )?;
        Ok(Run {
            decisions,
            ledger,
            events,
            forecasts,
            probe_view: probe_view.ok_or("missing probe view")?,
            history_len,
            copies,
        })
    }
}

#[derive(Serialize)]
pub(super) struct Gaps {
    pub(super) count: usize,
    pub(super) p95_ns: Option<u64>,
    pub(super) max_ns: Option<u64>,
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

pub(super) fn delta(value: Option<u64>, base: Option<u64>) -> Option<i128> {
    value.zip(base).map(|(a, b)| i128::from(a) - i128::from(b))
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
