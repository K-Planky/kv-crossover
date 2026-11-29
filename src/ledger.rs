//! Run the whole offered stream before selecting a measurement cohort.
use crate::{
    profile::Profile,
    replay::{Event, Phase, Replay, WorkerId},
    router::{Action, RouterView},
    workload::{Arrival, RequestId},
};
use std::{collections::BTreeMap, io::Write, num::NonZeroU64, ops::Range};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Completed,
    Rejected,
    DecodeCapacityFailure,
}
struct Row {
    placement: Option<(WorkerId, Action)>,
    status: Status,
    arrival_ns: u64,
    first_ns: Option<u64>,
    last_ns: Option<u64>,
    emitted: usize,
    contested: bool,
}
impl Row {
    fn action(&self) -> Option<&'static str> {
        self.placement.map(|(_, a)| match a {
            Action::Wait => "wait",
            Action::Recompute => "recompute",
            Action::Transfer { .. } => "transfer",
        })
    }
}
pub struct Ledger {
    rows: BTreeMap<RequestId, Row>,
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
        mut replay: Replay<'_>,
        mut choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
        mut observe: impl FnMut(u64, &Event),
    ) -> Result<Self, String> {
        let mut rows = BTreeMap::new();
        while let Some(e) = replay.step()? {
            let now = replay.now_ns();
            observe(now, &e);
            match e {
                Event::Arrival(id) => {
                    let view = replay.router_view(id)?;
                    let contested = view.contested_opportunity();
                    let sampled = replay.take_sampled_report(id);
                    let placement = choose(id, sampled.as_ref().unwrap_or(&view))
                        .map_err(|e| format!("request {}: {e}", id.0))?
                        .filter(|&(w, a)| sampled.is_none() || view.offers(w, a));
                    let status = if let Some((w, a)) = placement {
                        replay.place(w, id, a)?;
                        Status::Completed
                    } else {
                        replay.reject_current(id);
                        Status::Rejected
                    };
                    rows.insert(
                        id,
                        Row {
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
                    rows.get_mut(&id).unwrap().status = Status::DecodeCapacityFailure
                }
                _ => (),
            }
        }
        for (id, row) in &rows {
            if row.status == Status::Completed
                && row.emitted != replay.request(*id).unwrap().output_length
            {
                return Err(format!(
                    "request {}: replay drained before completion",
                    id.0
                ));
            }
        }
        Ok(Self {
            rows,
            delivered_bytes: replay.delivered_bytes(),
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
        for r in self
            .rows
            .values()
            .filter(|r| window.contains(&r.arrival_ns))
        {
            s.offered += 1;
            s.contested += usize::from(r.contested);
            *s.action_counts
                .entry(r.action().unwrap_or("none"))
                .or_default() += 1;
            let ttft = r.first_ns.map(|t| t - r.arrival_ns);
            ttfts.extend(ttft);
            let first_ok = ttft.is_some_and(|t| t <= ttft_target_ns);
            let gaps = r.emitted.saturating_sub(1);
            let slow = gaps > 0
                && u128::from(r.last_ns.unwrap() - r.first_ns.unwrap())
                    > u128::from(tpot_target_ns) * gaps as u128;
            s.ttft_misses += usize::from(!first_ok);
            s.tpot_misses += usize::from(slow);
            s.incomplete += usize::from(r.status != Status::Completed);
            s.on_time += usize::from(r.status == Status::Completed && first_ok && !slow);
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
