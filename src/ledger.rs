//! Run the whole offered stream before selecting a measurement cohort.
use crate::{
    profile::Profile,
    replay::{Event, Phase, Replay, WorkerId},
    router::{Action, CopyMenu, RouterView},
    workload::{Arrival, RequestId},
};
use std::{collections::BTreeMap, io::Write, num::NonZeroU64, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    Completed,
    Rejected,
    DecodeCapacityFailure,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Outcome {
    placement: Option<(WorkerId, Action)>,
    status: OutcomeStatus,
    arrival_ns: u64,
    first_ns: Option<u64>,
    last_ns: Option<u64>,
    emitted: usize,
    contested: bool,
}
impl Outcome {
    pub fn placement(&self) -> Option<(WorkerId, Action)> {
        self.placement
    }

    pub fn status(&self) -> OutcomeStatus {
        self.status
    }

    pub fn ttft_ns(&self) -> Option<u64> {
        self.first_ns.map(|t| t - self.arrival_ns)
    }

    /// Measured time per output token, including partial responses with a gap.
    pub fn tpot_ns(&self) -> Option<f64> {
        (self.emitted > 1).then(|| {
            (self.last_ns.unwrap() - self.first_ns.unwrap()) as f64 / (self.emitted - 1) as f64
        })
    }

    fn misses_tpot(&self, target_ns: u64) -> bool {
        let gaps = self.emitted.saturating_sub(1);
        gaps > 0
            && u128::from(self.last_ns.unwrap() - self.first_ns.unwrap())
                > u128::from(target_ns) * gaps as u128
    }

    pub fn on_time(&self, ttft_target_ns: u64, tpot_target_ns: u64) -> bool {
        self.status == OutcomeStatus::Completed
            && self.ttft_ns().is_some_and(|t| t <= ttft_target_ns)
            && !self.misses_tpot(tpot_target_ns)
    }

    fn action(&self) -> Option<&'static str> {
        self.placement.map(|(_, a)| match a {
            Action::Wait => "wait",
            Action::Recompute => "recompute",
            Action::Transfer { .. } => "transfer",
        })
    }
}
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Ledger {
    rows: BTreeMap<RequestId, Outcome>,
    delivered_bytes: u128,
}
impl Ledger {
    /// None means the router rejected this arrival. Unexpected routing, placement or clock
    /// errors abort the run: an incomplete ledger must not look like a measured result.
    pub fn run(
        arrivals: Vec<Arrival>,
        rate: NonZeroU64,
        profile: &Profile,
        kv_bytes_each: u64,
        choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
    ) -> Result<Self, String> {
        Self::drain(Replay::new(arrivals, rate, profile, kv_bytes_each)?, choose)
    }
    pub fn drain(
        replay: Replay<'_>,
        choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
    ) -> Result<Self, String> {
        Self::drain_observed(replay, choose, |_, _| {})
    }
    /// The observer sees executed events, never feeds state back into the scorer.
    pub fn drain_observed(
        replay: Replay<'_>,
        choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
        observe: impl FnMut(u64, &Event),
    ) -> Result<Self, String> {
        Self::drain_observed_with_menu(replay, CopyMenu::Longest, choose, observe)
    }

    /// The chooser must use this menu. Revalidate a stale choice against the
    /// same menu on fresh state, without scoring or picking a replacement.
    pub fn drain_observed_with_menu(
        replay: Replay<'_>,
        menu: CopyMenu,
        choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
        observe: impl FnMut(u64, &Event),
    ) -> Result<Self, String> {
        Self::drain_prepared(replay, menu, |_, _| Ok(()), choose, observe).map(|(ledger, _)| ledger)
    }

    /// Execution-side preparation runs after arrival publication, before the
    /// fresh router view. Return injected deliveries separately from the ledger total.
    pub(crate) fn drain_prepared(
        mut replay: Replay<'_>,
        menu: CopyMenu,
        mut prepare: impl FnMut(&mut Replay<'_>, RequestId) -> Result<(), String>,
        mut choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
        mut observe: impl FnMut(u64, &Event),
    ) -> Result<(Self, u128), String> {
        let mut rows = BTreeMap::new();
        while let Some(e) = replay.step()? {
            let now = replay.now_ns();
            observe(now, &e);
            match e {
                Event::Arrival(id) => {
                    prepare(&mut replay, id).map_err(|e| format!("request {}: {e}", id.0))?;
                    let view = replay.router_view(id)?;
                    let contested = view.contested_opportunity_for(menu);
                    let sampled = replay.take_sampled_report(id);
                    let placement = choose(id, sampled.as_ref().unwrap_or(&view))
                        .map_err(|e| format!("request {}: {e}", id.0))?
                        .filter(|&(w, a)| sampled.is_none() || view.offers(menu, w, a));
                    let status = if let Some((w, a)) = placement {
                        replay.place(w, id, a)?;
                        OutcomeStatus::Completed
                    } else {
                        replay.reject_current(id);
                        OutcomeStatus::Rejected
                    };
                    rows.insert(
                        id,
                        Outcome {
                            placement,
                            status,
                            arrival_ns: now,
                            first_ns: None,
                            last_ns: None,
                            emitted: 0,
                            contested,
                        },
                    );
                }
                Event::WorkDone(_, Phase::Decode(ids)) => {
                    for id in ids {
                        let row = rows.get_mut(&id).unwrap();
                        row.first_ns.get_or_insert(now);
                        row.last_ns = Some(now);
                        row.emitted += 1;
                    }
                }
                Event::DecodeCapacityFailure(_, id) => {
                    rows.get_mut(&id).unwrap().status = OutcomeStatus::DecodeCapacityFailure
                }
                _ => (),
            }
        }
        for (id, row) in &rows {
            if row.status == OutcomeStatus::Completed
                && row.emitted != replay.request(*id).unwrap().output_length
            {
                return Err(format!(
                    "request {}: replay drained before completion",
                    id.0
                ));
            }
        }
        Ok((
            Self {
                rows,
                delivered_bytes: replay.delivered_bytes(),
            },
            replay.injected_delivered_bytes(),
        ))
    }
    /// Earliest executed placement difference (rejections included), across the
    /// entire paired stream. Validate IDs and ticks even after finding a difference.
    pub fn first_placement_difference(
        &self,
        other: &Self,
    ) -> Result<Option<(u64, RequestId)>, String> {
        if self.rows.len() != other.rows.len() {
            return Err("paired ledgers have different arrival counts".into());
        }
        let mut first = None;
        for ((id, a), (other_id, b)) in self.rows.iter().zip(&other.rows) {
            if id != other_id || a.arrival_ns != b.arrival_ns {
                return Err(format!("paired ledgers disagree at request {}", id.0));
            }
            if a.placement != b.placement {
                let key = (a.arrival_ns, *id);
                first = Some(first.map_or(key, |previous: (u64, RequestId)| previous.min(key)));
            }
        }
        Ok(first)
    }

    pub fn outcome(&self, id: RequestId) -> Option<&Outcome> {
        self.rows.get(&id)
    }

    pub fn delivered_bytes(&self) -> u128 {
        self.delivered_bytes
    }

    pub fn measured_outcomes(
        &self,
        window: Range<u64>,
    ) -> impl Iterator<Item = (RequestId, &Outcome)> {
        self.rows.iter().filter_map(move |(&id, outcome)| {
            window
                .contains(&outcome.arrival_ns)
                .then_some((id, outcome))
        })
    }

    pub fn write_csv(&self, out: impl Write) -> csv::Result<()> {
        let mut w = csv::Writer::from_writer(out);
        w.write_record([
            "request_id",
            "worker",
            "action",
            "status",
            "arrival_ns",
            "first_token_ns",
            "last_token_ns",
            "emitted_tokens",
            "contested_opportunity",
        ])?;
        for (id, r) in &self.rows {
            let worker = r.placement.map(|(w, _)| match w {
                WorkerId::A => "A",
                WorkerId::B => "B",
            });
            w.serialize((
                id.0,
                worker,
                r.action(),
                &r.status,
                r.arrival_ns,
                r.first_ns,
                r.last_ns,
                r.emitted,
                r.contested,
            ))?;
        }
        Ok(w.flush()?)
    }
    pub fn summarize(
        &self,
        window: Range<u64>,
        ttft_target_ns: u64,
        tpot_target_ns: u64,
    ) -> Result<Summary, String> {
        if window.is_empty() {
            return Err("measurement window must have positive duration".into());
        }
        let mut s = Summary {
            run_delivered_bytes: self.delivered_bytes,
            ..Default::default()
        };
        let mut ttfts = Vec::new();
        for (_, r) in self.measured_outcomes(window.clone()) {
            s.offered += 1;
            s.contested += usize::from(r.contested);
            *s.action_counts
                .entry(r.action().unwrap_or("none"))
                .or_default() += 1;
            let ttft = r.ttft_ns();
            ttfts.extend(ttft);
            s.ttft_misses += usize::from(ttft.is_none_or(|t| t > ttft_target_ns));
            s.tpot_misses += usize::from(r.misses_tpot(tpot_target_ns));
            s.incomplete += usize::from(r.status != OutcomeStatus::Completed);
            s.on_time += usize::from(r.on_time(ttft_target_ns, tpot_target_ns));
        }
        ttfts.sort_unstable();
        // Nearest rank ceil(0.95*n), expressed without a product that could overflow.
        s.p95_ttft_ns = ttfts
            .len()
            .checked_sub(ttfts.len() / 20 + 1)
            .map(|i| ttfts[i]);
        s.goodput_per_second = s.on_time as f64 / ((window.end - window.start) as f64 / 1e9);
        s.on_time_fraction = (s.offered != 0).then(|| s.on_time as f64 / s.offered as f64);
        Ok(s)
    }
}
#[derive(Debug, Default)]
pub struct Summary {
    pub offered: usize,
    pub contested: usize,
    pub on_time: usize,
    pub ttft_misses: usize,
    pub tpot_misses: usize,
    pub incomplete: usize,
    pub goodput_per_second: f64,
    pub on_time_fraction: Option<f64>,
    pub p95_ttft_ns: Option<u64>,
    pub action_counts: BTreeMap<&'static str, usize>,
    pub run_delivered_bytes: u128,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_difference_includes_warmup_and_transfer_cut() {
        let make = |first_cut, second_tick, second_worker| Ledger {
            rows: [
                (RequestId(1), 10, WorkerId::A, first_cut),
                (RequestId(2), second_tick, second_worker, 3),
            ]
            .into_iter()
            .map(|(id, arrival_ns, worker, prefix_blocks)| {
                (
                    id,
                    Outcome {
                        placement: Some((worker, Action::Transfer { prefix_blocks })),
                        status: OutcomeStatus::Completed,
                        arrival_ns,
                        first_ns: Some(arrival_ns + 1),
                        last_ns: Some(arrival_ns + 1),
                        emitted: 1,
                        contested: false,
                    },
                )
            })
            .collect(),
            delivered_bytes: 0,
        };
        // Tied warm-up arrivals keep file order. Merely changing the cut counts.
        let nominal = make(1, 10, WorkerId::A);
        let aware = make(2, 10, WorkerId::B);
        assert_eq!(nominal.first_placement_difference(&nominal), Ok(None));
        assert_eq!(
            nominal.first_placement_difference(&aware),
            Ok(Some((10, RequestId(1))))
        );
        assert!(
            nominal
                .first_placement_difference(&make(2, 11, WorkerId::B))
                .is_err()
        );
    }
}
