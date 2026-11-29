//! Frozen v1 designed workload. Recorded output lengths stay on the execution side.
use super::{BlockId, Event, Replay, WorkerId};
use crate::{
    BLOCK_TOKENS, TraceRequest,
    ledger::Ledger,
    profile::{self, Profile},
    router::{Action, CopyMenu, PhaseShape, RouterView, WorkerActivity},
    workload::{Arrival, RequestId, sha256_hex},
};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU64, ops::Range};

const NS_PER_MS: u64 = 1_000_000;
const SHARED_BLOCKS: usize = 12;
pub const PROBE: RequestId = RequestId(8);
pub const NEIGHBOR: RequestId = RequestId(7);
pub const MEASURE_MS: Range<u64> = 5_000..8_000;
pub const RATES: [u64; 4] = [536_870_912, 1_073_741_824, 2_147_483_648, 13_421_772_800];
pub const SEEDS: [u64; 3] = [11, 23, 47];
pub const ORDERS: [[u64; 3]; 3] = [[1, 2, 3], [2, 3, 1], [3, 1, 2]];

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Traffic {
    NoInjection,
    Independent,
    Joinable,
}
pub const TRAFFIC: [Traffic; 3] = [
    Traffic::NoInjection,
    Traffic::Independent,
    Traffic::Joinable,
];

#[derive(Clone, Copy)]
pub struct Cell {
    pub rate: NonZeroU64,
    pub traffic: Traffic,
}

pub struct Workload {
    arrivals: Vec<Arrival>,
    first_family: u64,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Decision {
    pub request_id: usize,
    pub placement: Option<(WorkerId, Action)>,
    pub new_copy_bytes: u64,
    pub joined_batches: usize,
    /// Remainders at admission, not extra physical traffic. Can recur across waiters.
    pub joined_remaining_bytes: u128,
    pub independent_batches: usize,
}

pub struct Run {
    pub ledger: Ledger,
    pub decisions: Vec<Decision>,
    /// Same binary only; the rate is intentionally excluded from the idle state digest.
    pub initial_state_sha256: String,
    pub injected_delivered_bytes: u128,
    pub routed_delivered_bytes: u128,
}

fn family_hashes(family: u64) -> Vec<u64> {
    (1..=SHARED_BLOCKS as u64)
        .map(|i| 100 * family + i)
        .collect()
}

fn arrival(
    id: usize,
    arrival_ms: u64,
    input_length: usize,
    output_length: usize,
    hash_ids: Vec<u64>,
) -> Arrival {
    Arrival {
        id: RequestId(id),
        request: TraceRequest {
            arrival_ms,
            input_length,
            output_length,
            hash_ids,
        },
    }
}

impl Workload {
    pub fn new(seed: u64) -> Result<Self, String> {
        let index = SEEDS
            .iter()
            .position(|&s| s == seed)
            .ok_or_else(|| format!("designed.seed: unregistered seed {seed}"))?;
        let order = ORDERS[index];
        let mut arrivals: Vec<_> = (1..=4)
            .map(|f| arrival(f as usize, (f - 1) * 1_000, 6_144, 1, family_hashes(f)))
            .collect();
        arrivals.extend([
            arrival(5, 4_000, 512, 1, vec![900_001]),
            arrival(6, 4_900, 8_065, 64, (910_001..=910_016).collect()),
            arrival(7, 4_900, 512, 256, vec![900_001]),
        ]);
        for (wave, family) in order.into_iter().enumerate() {
            for (i, (offset_ms, input, output)) in [(0, 6_472, 96), (0, 6_528, 64), (25, 6_592, 32)]
                .into_iter()
                .enumerate()
            {
                let mut hashes = family_hashes(family);
                hashes.push(100 * family + 13 + i as u64);
                arrivals.push(arrival(
                    PROBE.0 + wave * 3 + i,
                    MEASURE_MS.start + wave as u64 * 500 + offset_ms,
                    input,
                    output,
                    hashes,
                ));
            }
        }
        debug_assert!(arrivals.iter().all(|a| profile::supported(&a.request)
            && a.request.hash_ids.len() == a.request.input_length.div_ceil(BLOCK_TOKENS)));
        Ok(Self {
            arrivals,
            first_family: order[0],
        })
    }

    pub fn arrivals(&self) -> &[Arrival] {
        &self.arrivals
    }

    pub fn measured_ns() -> Range<u64> {
        MEASURE_MS.start * NS_PER_MS..MEASURE_MS.end * NS_PER_MS
    }

    /// The caller chooses every measured arrival on its fresh view, not the
    /// forced warm-up. The observer gets executed events for receipt/token audits.
    pub fn run(
        &self,
        profile: &Profile,
        kv_bytes_each: u64,
        cell: Cell,
        menu: CopyMenu,
        mut choose: impl FnMut(RequestId, &RouterView) -> Result<Option<(WorkerId, Action)>, String>,
        observe: impl FnMut(u64, &Event),
    ) -> Result<Run, String> {
        let replay = Replay::new(self.arrivals.clone(), cell.rate, profile, kv_bytes_each)?;
        let mut digest = None;
        let mut decisions = Vec::new();
        let (ledger, injected_delivered_bytes) = Ledger::drain_prepared(
            replay,
            menu,
            |r, id| {
                if id != PROBE {
                    return Ok(());
                }
                digest = Some(initial_state_digest(r)?);
                let family = match cell.traffic {
                    Traffic::NoInjection => return Ok(()),
                    Traffic::Independent => 4,
                    Traffic::Joinable => self.first_family,
                };
                r.inject_copy(WorkerId::B, self.blocks(family))
            },
            |id, view| {
                let warmup = match id.0 {
                    1..=4 | 6 => Some((WorkerId::A, Action::Recompute)),
                    5 => Some((WorkerId::B, Action::Recompute)),
                    7 => Some((WorkerId::B, Action::Wait)),
                    _ => None,
                };
                if warmup.is_some() {
                    return Ok(warmup);
                }
                let placement = choose(id, view)?;
                decisions.push(selected_work(id, view, menu, placement)?);
                Ok(placement)
            },
            observe,
        )?;
        let routed_delivered_bytes = ledger.delivered_bytes() - injected_delivered_bytes;
        let selected_new_bytes: u128 = decisions.iter().map(|d| u128::from(d.new_copy_bytes)).sum();
        if selected_new_bytes != routed_delivered_bytes {
            return Err(
                "designed replay: selected new bytes do not match physical routed deliveries"
                    .into(),
            );
        }
        Ok(Run {
            ledger,
            decisions,
            initial_state_sha256: digest.ok_or("designed replay: probe did not arrive")?,
            injected_delivered_bytes,
            routed_delivered_bytes,
        })
    }

    fn blocks(&self, family: u64) -> Vec<BlockId> {
        BlockId::prompt(&self.arrivals[(family - 1) as usize].request)
    }
}

fn initial_state_digest(r: &Replay<'_>) -> Result<String, String> {
    let [a, b] = &r.workers;
    // The forced warm-up actually computed these prefixes. Nothing has used the link yet.
    for family in 1..=4 {
        for block in BlockId::prompt(&r.requests[&RequestId(family)]) {
            if !a.cache.contains(&block) || b.cache.contains(&block) {
                return Err(format!(
                    "designed setup: expected family {family} on A only"
                ));
            }
        }
    }
    if !b
        .responses
        .iter()
        .any(|j| j.id == NEIGHBOR && j.processed > j.input)
        || !matches!(&b.activity, WorkerActivity::Running(phase)
            if matches!(&phase.shape, PhaseShape::Decode(steps) if steps.iter().any(|s| s.id == NEIGHBOR)))
    {
        return Err("designed setup: neighbor 7 is not already decoding on B".into());
    }
    if r.link.next_finish()?.is_some()
        || r.delivered_bytes() != 0
        || !r.waiters.is_empty()
        || !r.pending.is_empty()
    {
        return Err("designed setup: expected an unused, idle link before injection".into());
    }
    // This is an execution-side fingerprint, never router input. Worker debug
    // state is ordered (queues and BTree cache) and includes pins, LRU ages,
    // scheduler phase/turn, actual job progress and completed-output counters.
    let state = format!("{}:{:?}", r.now_ns(), r.workers);
    Ok(sha256_hex(state))
}

fn selected_work(
    id: RequestId,
    view: &RouterView,
    menu: CopyMenu,
    placement: Option<(WorkerId, Action)>,
) -> Result<Decision, String> {
    let mut decision = Decision {
        request_id: id.0,
        placement,
        new_copy_bytes: 0,
        joined_batches: 0,
        joined_remaining_bytes: 0,
        independent_batches: 0,
    };
    if let Some((worker, action)) = placement {
        if !view.offers(menu, worker, action) {
            return Err(format!(
                "designed placement {worker:?}/{action:?} is not feasible in {menu:?}"
            ));
        }
        if let Action::Transfer { prefix_blocks } = action {
            let plan = view.workers[worker as usize]
                .copy_plans(menu)
                .iter()
                .find(|p| p.prefix_blocks == prefix_blocks)
                .ok_or("designed transfer plan not found")?;
            decision.new_copy_bytes = plan.new_bytes;
            decision.joined_batches = plan.joined_batches.len();
            decision.joined_remaining_bytes = plan
                .joined_batches
                .iter()
                .map(|&i| u128::from(view.transfers[i].remaining_bytes))
                .sum();
            decision.independent_batches = view.transfers.len() - plan.joined_batches.len();
        }
    }
    Ok(decision)
}

#[cfg(test)]
mod tests;
