//! Single-threaded event clock for both workers and the shared link.
use crate::{
    BLOCK_TOKENS, TraceRequest,
    kv::BYTES_PER_TOKEN,
    kv::{Cache, Lease},
    link::Link,
    profile::{self, Profile},
    router::{
        Action, CopyPlan, DecodeStepView, DispatchedPhase, JobView, PendingJobView, PhaseShape,
        RouterView, ScheduleView, SchedulerTurn, TransferView, WorkerActivity, WorkerView,
    },
    workload::{Arrival, RequestId},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque},
    num::NonZeroU64,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
pub enum WorkerId {
    A,
    B,
}
impl WorkerId {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}
pub use crate::kv::BlockId;
pub mod crossover;
pub mod designed;
pub mod prefix_oracle;
#[cfg(test)]
mod prefix_plans_tests;
#[cfg(test)]
mod schedule_view_tests;
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
pub enum Phase {
    Prefill { id: RequestId, new_tokens: usize },
    Decode(Vec<RequestId>),
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
pub enum Event {
    WorkDone(WorkerId, Phase),
    BlockReceived(WorkerId, BlockId),
    Arrival(RequestId),
    DecodeCapacityFailure(WorkerId, RequestId),
}
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Tick {
    SampleReport(RequestId),
    Publish(Event),
    Dispatch(WorkerId),
}

#[derive(Debug)]
struct Job {
    id: RequestId,
    processed: usize,
    input: usize,
    outputs_left: usize,
    lease: Lease,
}
impl Job {
    fn observe(&self) -> JobView {
        JobView {
            id: self.id,
            input_tokens: self.input,
            processed_tokens: self.processed,
        }
    }
}
struct PendingJob {
    job: Job,
    destination: WorkerId,
    blocks_left: usize,
    admission_order: u64,
}
#[derive(Debug)]
struct Worker {
    prompts: VecDeque<Job>,
    responses: VecDeque<Job>,
    cache: Cache,
    activity: WorkerActivity,
    turn: SchedulerTurn,
    completed: u64,
    emitted_on_completion: u128,
}
impl Worker {
    fn new(kv_bytes: u64) -> Self {
        Self {
            prompts: VecDeque::new(),
            responses: VecDeque::new(),
            cache: Cache::new(kv_bytes),
            activity: WorkerActivity::Idle,
            turn: SchedulerTurn::Decode,
            completed: 0,
            emitted_on_completion: 0,
        }
    }
    fn next_phase(&self) -> Option<PhaseShape> {
        if (self.turn == SchedulerTurn::Prefill || self.responses.is_empty())
            && let Some(j) = self.prompts.front()
        {
            return Some(PhaseShape::Prefill {
                id: j.id,
                cached_tokens: j.processed,
                new_tokens: (j.input - j.processed).min(profile::CHUNK),
            });
        }
        (!self.responses.is_empty()).then(|| {
            PhaseShape::Decode(
                self.responses
                    .iter()
                    .take(profile::BATCH)
                    .map(|j| DecodeStepView {
                        id: j.id,
                        context_tokens: j.processed,
                    })
                    .collect(),
            )
        })
    }
    fn finish(&mut self, phase: &Phase, now: u64) -> Vec<RequestId> {
        let mut failed = Vec::new();
        match phase {
            Phase::Prefill { id, new_tokens } => {
                let j = self.prompts.front_mut().unwrap();
                debug_assert_eq!(j.id, *id);
                j.processed += new_tokens;
                self.cache.computed(&mut j.lease, j.processed, now);
                if j.processed == j.input {
                    self.responses.push_back(self.prompts.pop_front().unwrap());
                }
                self.turn = SchedulerTurn::Decode;
            }
            Phase::Decode(ids) => {
                let mut continuing = Vec::new();
                for id in ids {
                    let mut j = self.responses.pop_front().unwrap();
                    debug_assert_eq!(j.id, *id);
                    j.processed += 1;
                    j.outputs_left -= 1;
                    if j.outputs_left == 0 {
                        self.completed += 1;
                        self.emitted_on_completion += (j.processed - j.input) as u128;
                        self.cache.release(j.lease, now);
                    } else {
                        continuing.push(j);
                    }
                }
                // All departures from this batch free their KV before survivors grow.
                for mut j in continuing {
                    if self.cache.grow(&mut j.lease) {
                        self.responses.push_back(j);
                    } else {
                        failed.push(j.id);
                        self.cache.release(j.lease, now);
                    }
                }
                self.turn = SchedulerTurn::Prefill;
            }
        }
        failed
    }
}
#[derive(Clone)]
struct CopyBatch {
    destination: WorkerId,
    blocks: Vec<BlockId>,
    injected: bool,
}

pub struct Replay<'p> {
    now_ns: u64,
    events: BinaryHeap<Reverse<(u64, u8, u64, Tick)>>,
    sequence: u64,
    requests: HashMap<RequestId, TraceRequest>,
    awaiting_placement: HashSet<RequestId>,
    current_arrival: Option<RequestId>,
    sampled_reports: HashMap<RequestId, RouterView>,
    workers: [Worker; 2],
    profile: &'p Profile,
    link: Link<CopyBatch>,
    injected_delivered_bytes: u128,
    // One waiter list per physical block; one job may depend on several batches.
    waiters: BTreeMap<(WorkerId, BlockId), Vec<RequestId>>,
    pending: BTreeMap<RequestId, PendingJob>,
    next_pending_order: u64,
}
impl<'p> Replay<'p> {
    pub fn new(
        arrivals: Vec<Arrival>,
        link_bytes_per_second: NonZeroU64,
        profile: &'p Profile,
        kv_bytes_each: u64,
    ) -> Result<Self, String> {
        let timed = arrivals
            .into_iter()
            .map(|a| {
                let at = a.request.arrival_ms.checked_mul(1_000_000).ok_or_else(|| {
                    format!("request {}: timestamp exceeds nanosecond range", a.id.0)
                })?;
                Ok((at, a))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Self::at_times(timed, link_bytes_per_second, profile, kv_bytes_each)
    }
    /// Explicit replay nanoseconds; never round scaled gaps to whole milliseconds.
    pub fn at_times(
        arrivals: Vec<(u64, Arrival)>,
        link_bytes_per_second: NonZeroU64,
        profile: &'p Profile,
        kv_bytes_each: u64,
    ) -> Result<Self, String> {
        Self::with_report_delay(arrivals, link_bytes_per_second, profile, kv_bytes_each, 0)
    }
    /// Sample observable state at max(0, arrival-delay), without changing physical work.
    pub fn with_report_delay(
        arrivals: Vec<(u64, Arrival)>,
        link_bytes_per_second: NonZeroU64,
        profile: &'p Profile,
        kv_bytes_each: u64,
        delay_ns: u64,
    ) -> Result<Self, String> {
        let mut replay = Self {
            now_ns: 0,
            events: BinaryHeap::new(),
            sequence: 0,
            requests: HashMap::new(),
            awaiting_placement: HashSet::new(),
            current_arrival: None,
            sampled_reports: HashMap::new(),
            workers: std::array::from_fn(|_| Worker::new(kv_bytes_each)),
            profile,
            link: Link::new(link_bytes_per_second),
            injected_delivered_bytes: 0,
            waiters: BTreeMap::new(),
            pending: BTreeMap::new(),
            next_pending_order: 0,
        };
        let mut previous_id = None;
        for (at, Arrival { id, request }) in arrivals {
            if id.0 == 0 || previous_id.is_some_and(|last| last >= id) {
                return Err(format!(
                    "request {}: expected increasing source line IDs",
                    id.0
                ));
            }
            previous_id = Some(id);
            if delay_ns > 0 {
                replay.schedule(at.saturating_sub(delay_ns), Tick::SampleReport(id))?;
            }
            replay.schedule(at, Tick::Publish(Event::Arrival(id)))?;
            replay.requests.insert(id, request);
        }
        Ok(replay)
    }
    fn schedule(&mut self, at: u64, tick: Tick) -> Result<(), String> {
        let priority = match tick {
            Tick::Dispatch(_) => 3,
            Tick::Publish(Event::Arrival(_)) => 2,
            Tick::SampleReport(_) => 1,
            _ => 0,
        };
        let seq = self.sequence;
        self.sequence = seq.checked_add(1).ok_or("event sequence overflow")?;
        self.events.push(Reverse((at, priority, seq, tick)));
        Ok(())
    }
    pub fn now_ns(&self) -> u64 {
        self.now_ns
    }
    pub fn link_bytes_per_second(&self) -> NonZeroU64 {
        self.link.rate
    }
    /// Project only currently observable state, without advancing replay.
    pub fn router_view(&self, id: RequestId) -> Result<RouterView, String> {
        if self.current_arrival != Some(id) || !self.awaiting_placement.contains(&id) {
            return Err(format!(
                "request {}: not the current unplaced arrival",
                id.0
            ));
        }
        self.project_view(id)
    }
    pub(crate) fn take_sampled_report(&mut self, id: RequestId) -> Option<RouterView> {
        self.sampled_reports.remove(&id)
    }
    fn project_view(&self, id: RequestId) -> Result<RouterView, String> {
        let r = &self.requests[&id];
        if !(1..profile::CONTEXT).contains(&r.input_length) {
            return Err(format!("request {}: unsupported prompt length", id.0));
        }
        let blocks = BlockId::prompt(r);
        let transfers: Vec<_> = self
            .link
            .observed(self.now_ns)
            .into_iter()
            .map(|(remaining_bytes, batch)| TransferView {
                destination: batch.destination,
                blocks: batch.blocks,
                remaining_bytes,
            })
            .collect();
        let [pending_a, pending_b] = self.observe_pending(&transfers)?;
        let workers = [(WorkerId::A, pending_a), (WorkerId::B, pending_b)].map(|(dst, pending)| {
            let w = &self.workers[dst as usize];
            let matched = blocks.iter().take_while(|b| w.cache.contains(b)).count();
            let cached_tokens = matched * BLOCK_TOKENS;
            let can_admit_local = w.cache.can_allocate(
                (r.input_length - cached_tokens + 1) as u64,
                &blocks[..matched],
            );
            let schedule = ScheduleView {
                activity: w.activity.clone(),
                turn: w.turn,
                prefill: w.prompts.iter().map(Job::observe).collect(),
                decode: w.responses.iter().map(Job::observe).collect(),
                pending,
            };
            // Extend the resident prefix only across locally held, joinable or
            // remotely resident blocks. Unrelated synthetic arrivals cannot be joined.
            let mut longest_copy_prefix = matched;
            let mut resident_blocks = matched;
            let mut new_blocks = 0;
            let mut joined = BTreeSet::new();
            let mut feasible_cuts = Vec::new();
            for block in &blocks[matched..] {
                if w.cache.contains(block) {
                    resident_blocks += 1;
                } else if let Some(i) = transfers
                    .iter()
                    .position(|t| t.destination == dst && t.blocks.contains(block))
                {
                    joined.insert(i);
                } else if !w.cache.is_incoming(block) && self.is_resident(dst.other(), block) {
                    new_blocks += 1;
                } else {
                    break;
                }
                longest_copy_prefix += 1;
                let prefix_blocks = longest_copy_prefix;
                let suffix_and_first_token_slots =
                    (r.input_length - prefix_blocks * BLOCK_TOKENS + 1) as u64;
                let new_slots = (new_blocks * BLOCK_TOKENS) as u64;
                // A later cut may join an already reserved block and need
                // fewer slots, so a capacity miss doesn't end the scan.
                if w.cache.can_allocate(
                    suffix_and_first_token_slots + new_slots,
                    &blocks[..prefix_blocks],
                ) {
                    feasible_cuts.push(CopyPlan {
                        prefix_blocks,
                        resident_blocks,
                        suffix_and_first_token_slots,
                        new_bytes: new_slots * BYTES_PER_TOKEN,
                        joined_batches: joined.iter().copied().collect(),
                    });
                }
            }
            WorkerView {
                feasible_cuts,
                longest_copy_prefix,
                cached_tokens,
                can_admit_local,
                schedule,
            }
        });
        let completed: u128 = self.workers.iter().map(|w| u128::from(w.completed)).sum();
        let tokens: u128 = self.workers.iter().map(|w| w.emitted_on_completion).sum();
        let mean_output_tokens = tokens.div_ceil(completed.max(1)).max(1) as usize;
        Ok(RouterView {
            observed_at_ns: self.now_ns,
            link_rate: self.link.rate,
            input_tokens: r.input_length,
            workers,
            transfers,
            mean_output_tokens,
        })
    }
    fn observe_pending(
        &self,
        transfers: &[TransferView],
    ) -> Result<[Vec<PendingJobView>; 2], String> {
        // Observe after receipts at this tick. Each outstanding block a job
        // waits for belongs to a physical batch still present in this view.
        let mut required = HashMap::<RequestId, Vec<usize>>::new();
        for (index, t) in transfers.iter().enumerate() {
            for block in &t.blocks {
                if let Some(waiters) = self.waiters.get(&(t.destination, block.clone())) {
                    for &id in waiters {
                        let batches = required.entry(id).or_default();
                        if batches.last() != Some(&index) {
                            batches.push(index);
                        }
                    }
                }
            }
        }
        let mut pending: Vec<_> = self.pending.values().collect();
        pending.sort_unstable_by_key(|p| p.admission_order);
        let mut ordered = [Vec::new(), Vec::new()];
        for p in pending {
            let required_batches = required.remove(&p.job.id).ok_or_else(|| {
                format!(
                    "request {}: pending job has no observed copy batch",
                    p.job.id.0
                )
            })?;
            ordered[p.destination as usize].push(PendingJobView {
                job: p.job.observe(),
                required_batches,
            });
        }
        Ok(ordered)
    }
    pub(crate) fn reject_current(&mut self, id: RequestId) {
        debug_assert_eq!(self.current_arrival, Some(id));
        self.awaiting_placement.remove(&id);
    }
    pub fn place(&mut self, worker: WorkerId, id: RequestId, action: Action) -> Result<(), String> {
        match action {
            Action::Transfer { prefix_blocks } => self.transfer(worker, id, prefix_blocks),
            Action::Wait | Action::Recompute => self.enqueue(worker, id),
        }
    }
    /// Execution-side trace data, not a router view.
    pub fn request(&self, id: RequestId) -> Option<&TraceRequest> {
        self.requests.get(&id)
    }
    pub fn is_resident(&self, worker: WorkerId, block: &BlockId) -> bool {
        self.workers[worker as usize].cache.contains(block)
    }
    pub fn used_kv_tokens(&self, worker: WorkerId) -> u64 {
        self.workers[worker as usize].cache.used()
    }
    /// Match and pin the actual local prefix, reserving the remaining prompt and first decode slot.
    pub fn enqueue(&mut self, worker: WorkerId, id: RequestId) -> Result<(), String> {
        if !self.awaiting_placement.contains(&id) {
            return Err(format!("request {}: not awaiting placement", id.0));
        }
        let r = &self.requests[&id];
        if !profile::supported(r) {
            return Err(format!("request {}: unsupported lengths", id.0));
        }
        let (cached, lease) = self.workers[worker as usize]
            .cache
            .admit(r, self.now_ns)
            .ok_or_else(|| format!("request {}: insufficient KV on {worker:?}", id.0))?;
        let job = Job {
            lease,
            id,
            processed: cached,
            input: r.input_length,
            outputs_left: r.output_length,
        };
        self.awaiting_placement.remove(&id);
        self.ready(worker, job)
    }
    fn ready(&mut self, worker: WorkerId, job: Job) -> Result<(), String> {
        self.wake(worker)?;
        let cached = job.processed;
        let w = &mut self.workers[worker as usize];
        if cached == job.input {
            w.responses.push_back(job)
        } else {
            w.prompts.push_back(job)
        }
        Ok(())
    }
    fn wake(&mut self, worker: WorkerId) -> Result<(), String> {
        if self.workers[worker as usize].activity == WorkerActivity::Idle {
            self.schedule(self.now_ns, Tick::Dispatch(worker))?;
            self.workers[worker as usize].activity = WorkerActivity::DispatchScheduled;
        }
        Ok(())
    }
    pub fn delivered_bytes(&self) -> u128 {
        self.link.delivered_bytes
    }
    pub(crate) fn injected_delivered_bytes(&self) -> u128 {
        self.injected_delivered_bytes
    }

    /// Place a request using the first `prefix_blocks` complete blocks on `dst`.
    /// Join existing deliveries; batch only newly missing blocks into one copy.
    pub fn transfer(
        &mut self,
        dst: WorkerId,
        id: RequestId,
        prefix_blocks: usize,
    ) -> Result<(), String> {
        let src = dst.other();
        if !self.awaiting_placement.contains(&id) {
            return Err(format!("request {}: not awaiting placement", id.0));
        }
        let r = &self.requests[&id];
        let blocks = BlockId::prompt(r);
        if !profile::supported(r) || prefix_blocks == 0 || prefix_blocks > blocks.len() {
            return Err(format!(
                "request {}: unsupported transfer prefix/lengths",
                id.0
            ));
        }
        let mut missing = Vec::new();
        let mut new = Vec::new();
        for block in &blocks[..prefix_blocks] {
            if self.is_resident(dst, block) {
                continue;
            }
            missing.push(block.clone());
            if self.waiters.contains_key(&(dst, block.clone())) {
                continue;
            }
            if !self.is_resident(src, block) || self.workers[dst as usize].cache.is_incoming(block)
            {
                return Err(format!(
                    "request {}: block {block:?} unavailable for transfer to {dst:?}",
                    id.0
                ));
            }
            new.push(block.clone());
        }
        let admission_order = self.next_pending_order;
        let next_pending_order = admission_order
            .checked_add(u64::from(!missing.is_empty()))
            .ok_or_else(|| format!("request {}: pending admission order overflow", id.0))?;
        let (processed, lease) = self.workers[dst as usize]
            .cache
            .admit_prefix(r, blocks, prefix_blocks, &new, self.now_ns)
            .ok_or_else(|| format!("request {}: insufficient KV on {dst:?}", id.0))?;
        let job = Job {
            id,
            processed,
            lease,
            input: r.input_length,
            outputs_left: r.output_length,
        };
        self.awaiting_placement.remove(&id);
        if missing.is_empty() {
            return self.ready(dst, job);
        }
        self.next_pending_order = next_pending_order;
        self.pending.insert(
            id,
            PendingJob {
                job,
                destination: dst,
                blocks_left: missing.len(),
                admission_order,
            },
        );
        for block in missing {
            self.waiters.entry((dst, block)).or_default().push(id);
        }
        if !new.is_empty() {
            for block in &new {
                self.workers[src as usize].cache.pin(block, self.now_ns);
            }
            self.start_copy(CopyBatch {
                destination: dst,
                blocks: new,
                injected: false,
            });
        }
        Ok(())
    }
    fn start_copy(&mut self, batch: CopyBatch) {
        let bytes = batch.blocks.len() as u64 * BLOCK_TOKENS as u64 * BYTES_PER_TOKEN;
        self.link.start(self.now_ns, bytes, batch);
    }
    /// A physical copy without an initiating job. Empty waiter entries let
    /// later arrivals join and release the source pins even if nobody joins.
    fn inject_copy(&mut self, dst: WorkerId, blocks: Vec<BlockId>) -> Result<(), String> {
        let src = dst.other();
        if blocks.iter().any(|b| !self.is_resident(src, b)) {
            return Err(format!(
                "injected copy to {dst:?}: source prefix not resident"
            ));
        }
        self.workers[dst as usize].cache.reserve_batch(&blocks)?;
        for block in &blocks {
            self.workers[src as usize].cache.pin(block, self.now_ns);
            self.waiters.insert((dst, block.clone()), Vec::new());
        }
        self.start_copy(CopyBatch {
            destination: dst,
            blocks,
            injected: true,
        });
        Ok(())
    }
    /// Synthetic cache-warming delivery for controlled initial states, not a physical copy.
    pub fn receive_after(
        &mut self,
        worker: WorkerId,
        block: BlockId,
        delay_ns: NonZeroU64,
    ) -> Result<(), String> {
        let at = self
            .now_ns
            .checked_add(delay_ns.get())
            .ok_or_else(|| format!("block {block:?}: delivery time overflow"))?;
        self.workers[worker as usize].cache.reserve(&block)?;
        self.schedule(at, Tick::Publish(Event::BlockReceived(worker, block)))
    }
    /// Apply completions before arrivals, and dispatch after all arrivals at this tick.
    /// A clock/scheduling error is fatal to this run.
    pub fn step(&mut self) -> Result<Option<Event>, String> {
        self.current_arrival = None;
        loop {
            // Compare the next physical finish directly with the heap. A new
            // copy changes this deadline without leaving obsolete heap ticks.
            if let Some(end) = self.link.next_finish()?
                && self.events.peek().is_none_or(|e| end <= e.0.0)
            {
                for batch in self.link.finish(end) {
                    let bytes = batch.blocks.len() as u128
                        * BLOCK_TOKENS as u128
                        * u128::from(BYTES_PER_TOKEN);
                    self.link.delivered_bytes += bytes;
                    if batch.injected {
                        self.injected_delivered_bytes += bytes;
                    }
                    for block in batch.blocks {
                        self.schedule(
                            end,
                            Tick::Publish(Event::BlockReceived(batch.destination, block)),
                        )?;
                    }
                }
            }
            let Some(Reverse((at, _, _, tick))) = self.events.pop() else {
                return Ok(None);
            };
            self.now_ns = at;
            match tick {
                Tick::SampleReport(id) => {
                    self.sampled_reports.insert(id, self.project_view(id)?);
                }
                Tick::Dispatch(worker) => {
                    let w = &mut self.workers[worker as usize];
                    debug_assert_eq!(w.activity, WorkerActivity::DispatchScheduled);
                    if let Some(shape) = w.next_phase() {
                        let ns = shape.duration_ns(self.profile)?;
                        let phase = match &shape {
                            PhaseShape::Prefill { id, new_tokens, .. } => Phase::Prefill {
                                id: *id,
                                new_tokens: *new_tokens,
                            },
                            PhaseShape::Decode(batch) => {
                                Phase::Decode(batch.iter().map(|step| step.id).collect())
                            }
                        };
                        let end = at.checked_add(ns).ok_or_else(|| {
                            format!("worker {worker:?}: {phase:?} finish time overflow")
                        })?;
                        self.schedule(end, Tick::Publish(Event::WorkDone(worker, phase)))?;
                        self.workers[worker as usize].activity =
                            WorkerActivity::Running(DispatchedPhase {
                                started_at_ns: at,
                                shape,
                            });
                    } else {
                        w.activity = WorkerActivity::Idle;
                        w.turn = SchedulerTurn::Decode;
                    }
                }
                Tick::Publish(event) => {
                    match &event {
                        Event::WorkDone(worker, phase) => {
                            let w = &mut self.workers[*worker as usize];
                            let failed = w.finish(phase, at);
                            w.activity = WorkerActivity::Idle;
                            for id in failed {
                                self.schedule(
                                    at,
                                    Tick::Publish(Event::DecodeCapacityFailure(*worker, id)),
                                )?;
                            }
                            self.wake(*worker)?;
                        }
                        Event::BlockReceived(worker, block) => {
                            self.workers[*worker as usize].cache.receive(block, at);
                            if let Some(ids) = self.waiters.remove(&(*worker, block.clone())) {
                                self.workers[worker.other() as usize].cache.unpin(block, at);
                                for id in ids {
                                    self.workers[*worker as usize].cache.pin(block, at);
                                    let p = self.pending.get_mut(&id).unwrap();
                                    p.blocks_left -= 1;
                                    if p.blocks_left == 0 {
                                        let p = self.pending.remove(&id).unwrap();
                                        self.ready(*worker, p.job)?;
                                    }
                                }
                            }
                        }
                        Event::DecodeCapacityFailure(_, _) => (),
                        Event::Arrival(id) => {
                            self.awaiting_placement.insert(*id);
                            self.current_arrival = Some(*id);
                        }
                    }
                    return Ok(Some(event));
                }
            }
        }
    }
}
