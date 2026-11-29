//! Arrival-time observations and placement rules. No trace rows or event heap.
use crate::BLOCK_TOKENS;
use crate::{
    profile::{self, Profile},
    replay::{BlockId, WorkerId},
    workload::RequestId,
};
use std::num::NonZeroU64;

mod scheduler;
pub use scheduler::{ComputeForecast, DecisionForecast, PROJECTED_PHASE_CAP, PlacementForecast};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouterView {
    /// Replay tick of this observation (the sample tick for a delayed report).
    pub observed_at_ns: u64,
    pub input_tokens: usize,
    pub workers: [WorkerView; 2], // A, B
    pub transfers: Vec<TransferView>,
    pub(crate) link_rate: NonZeroU64,
    pub(crate) mean_output_tokens: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferView {
    pub destination: WorkerId,
    pub blocks: Vec<BlockId>,
    pub remaining_bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerView {
    pub cached_tokens: usize,
    pub can_admit_local: bool,
    pub schedule: ScheduleView,
    pub(crate) feasible_cuts: Vec<CopyPlan>,
    pub(crate) longest_copy_prefix: usize,
}
impl WorkerView {
    /// Remote extensions only, in increasing order of total prefix blocks.
    pub fn copy_plans(&self, menu: CopyMenu) -> &[CopyPlan] {
        match menu {
            CopyMenu::Longest => self.longest_copy().map_or(&[][..], std::slice::from_ref),
            CopyMenu::Budgeted => &self.feasible_cuts,
        }
    }

    fn longest_copy(&self) -> Option<&CopyPlan> {
        // The legacy menu tries the longest available prefix, not the longest
        // fitting prefix if those ever differ.
        self.feasible_cuts
            .last()
            .filter(|plan| plan.prefix_blocks == self.longest_copy_prefix)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CopyMenu {
    Longest,
    Budgeted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyPlan {
    /// Total target prefix, not the number of blocks to send.
    pub prefix_blocks: usize,
    /// Prefix blocks already resident to pin on the destination at admission.
    pub resident_blocks: usize,
    /// Private token slots to reserve at the destination, excluding copy reservations.
    pub suffix_and_first_token_slots: u64,
    /// Physical bytes from newly needed blocks, which are pinned at the source.
    pub new_bytes: u64,
    /// Distinct indices into `RouterView::transfers`, in physical batch start
    /// order. Each dependency uses the whole batch's remaining bytes.
    pub joined_batches: Vec<usize>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduleView {
    pub activity: WorkerActivity,
    /// Phase to try first at dispatch, falling back to the other if empty.
    /// If running, completion updates this preference before the next dispatch.
    pub turn: SchedulerTurn,
    /// Oldest ready first, including any chunk currently running.
    pub prefill: Vec<JobView>,
    /// Rotating batch order, including the running batch at the front.
    pub decode: Vec<JobView>,
    /// Blocked jobs in admission order, not yet in either ready queue.
    pub pending: Vec<PendingJobView>,
}
impl ScheduleView {
    fn jobs(&self) -> impl Iterator<Item = &JobView> {
        self.prefill
            .iter()
            .chain(&self.decode)
            .chain(self.pending.iter().map(|p| &p.job))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SchedulerTurn {
    #[default]
    Decode,
    Prefill,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WorkerActivity {
    #[default]
    Idle,
    /// The scheduler will choose the phase at dispatch, after tied arrivals.
    DispatchScheduled,
    Running(DispatchedPhase),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchedPhase {
    pub started_at_ns: u64,
    pub shape: PhaseShape,
}
impl DispatchedPhase {
    /// Derive residual service at the observation from public timing and elapsed
    /// time, not from a queued completion event.
    pub fn remaining_ns(&self, observed_at_ns: u64, profile: &Profile) -> Result<u64, String> {
        let elapsed = observed_at_ns
            .checked_sub(self.started_at_ns)
            .ok_or("phase starts after observation")?;
        Ok(self.shape.duration_ns(profile)?.saturating_sub(elapsed))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhaseShape {
    Prefill {
        id: RequestId,
        cached_tokens: usize,
        new_tokens: usize,
    },
    Decode(Vec<DecodeStepView>),
}
impl PhaseShape {
    pub(crate) fn duration_ns(&self, profile: &Profile) -> Result<u64, String> {
        match self {
            Self::Prefill {
                cached_tokens,
                new_tokens,
                ..
            } => profile.prefill_ns(*cached_tokens, *new_tokens),
            Self::Decode(batch) => {
                profile.decode_ns(&batch.iter().map(|j| j.context_tokens).collect::<Vec<_>>())
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeStepView {
    pub id: RequestId,
    pub context_tokens: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobView {
    pub id: RequestId,
    pub input_tokens: usize,
    /// Cached/processed prompt tokens, plus any already emitted output tokens.
    /// For a pending job, this includes the prefix reserved by its dependencies.
    pub processed_tokens: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingJobView {
    pub job: JobView,
    /// Distinct indices into this observation's `RouterView::transfers`, in
    /// physical start order. All listed batches must be received before ready.
    pub required_batches: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct LocalScore {
    pub worker: WorkerId,
    pub queued_and_active: usize,
    pub predicted_backlog_ns: u64,
    pub predicted_ttft_ns: u64,
}
#[derive(Clone, Copy)]
pub enum LocalPolicy {
    ShortestQueue,
    CacheAware,
}
impl LocalPolicy {
    pub fn choose(self, scores: &[LocalScore]) -> Option<WorkerId> {
        match self {
            Self::ShortestQueue => scores
                .iter()
                .min_by_key(|s| (s.queued_and_active, s.worker)),
            Self::CacheAware => scores
                .iter()
                .min_by_key(|s| (s.predicted_ttft_ns, s.worker)),
        }
        .map(|s| s.worker)
    }
}
fn add_ns(a: u64, b: u64) -> Result<u64, String> {
    a.checked_add(b)
        .ok_or_else(|| "predicted duration overflow".into())
}
fn prefill_ns(p: &Profile, mut cached: usize, input: usize) -> Result<u64, String> {
    let mut ns = 0;
    while cached < input {
        let new = (input - cached).min(profile::CHUNK);
        ns = add_ns(ns, p.prefill_ns(cached, new)?)?;
        cached += new;
    }
    Ok(ns)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CopyForecast {
    Nominal,
    #[serde(rename = "aware")]
    ContentionAware,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Wait,
    Recompute,
    Transfer { prefix_blocks: usize },
}
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct ActionScore {
    pub action: Action,
    pub placement: LocalScore,
    /// Complete blocks used at the destination, including those already resident.
    pub total_prefix_blocks: usize,
    pub new_copy_bytes: u64,
    pub joined_batch_count: usize,
    /// Whole-batch remainders from the observation, not additional physical bytes.
    pub joined_remaining_bytes: u128,
    pub predicted_blocks_ready_ns: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ForecastWinner {
    pub worker: WorkerId,
    pub action: Action,
    pub predicted_ttft_ns: u64,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct CopyOpportunity {
    pub remote_plan: bool,
    pub contested: bool,
    pub exposed: bool,
    pub nominal: Option<ForecastWinner>,
    pub aware: Option<ForecastWinner>,
}
impl CopyOpportunity {
    /// Compare placements, not forecast times. Two rejections do not differ.
    pub fn winner_changed(&self) -> bool {
        let placement = |w: ForecastWinner| (w.worker, w.action);
        self.nominal.map(placement) != self.aware.map(placement)
    }

    pub fn funnel_flip(&self) -> bool {
        self.exposed && self.winner_changed()
    }
}

fn rank(
    ttft_ns: u64,
    worker: WorkerId,
    action: Action,
    new_copy_bytes: u64,
    total_prefix_blocks: usize,
) -> (u64, bool, WorkerId, u64, bool, usize) {
    (
        ttft_ns,
        new_copy_bytes != 0,
        worker,
        new_copy_bytes,
        matches!(action, Action::Transfer { .. }),
        total_prefix_blocks,
    )
}

pub fn earliest(scores: &[ActionScore]) -> Option<&ActionScore> {
    scores.iter().min_by_key(|s| {
        rank(
            s.placement.predicted_ttft_ns,
            s.placement.worker,
            s.action,
            s.new_copy_bytes,
            s.total_prefix_blocks,
        )
    })
}

struct Candidate<'a> {
    action: Action,
    cached_tokens: usize,
    copy: Option<&'a CopyPlan>,
}
impl Candidate<'_> {
    fn new_bytes(&self) -> u64 {
        self.copy.map_or(0, |plan| plan.new_bytes)
    }
}
impl RouterView {
    /// Admission revalidates the advertised plan, never reroutes using fresh scores.
    pub(crate) fn offers(&self, menu: CopyMenu, worker: WorkerId, action: Action) -> bool {
        let w = &self.workers[worker as usize];
        match action {
            Action::Wait | Action::Recompute => w.can_admit_local,
            Action::Transfer { prefix_blocks } => w
                .copy_plans(menu)
                .iter()
                .any(|p| p.prefix_blocks == prefix_blocks),
        }
    }
    /// A feasible longest-menu plan overlaps at least one active physical
    /// batch it would not join.
    pub fn contested_opportunity(&self) -> bool {
        self.contested_opportunity_for(CopyMenu::Longest)
    }
    pub(crate) fn contested_opportunity_for(&self, menu: CopyMenu) -> bool {
        self.workers
            .iter()
            .flat_map(|w| w.copy_plans(menu))
            .any(|p| self.has_independent_batch(p))
    }
    fn has_independent_batch(&self, plan: &CopyPlan) -> bool {
        self.transfers.len() > plan.joined_batches.len()
    }

    /// Score both forecasts on this same longest-menu view without placing a job.
    pub fn copy_opportunity(&self, profile: &Profile) -> Result<CopyOpportunity, String> {
        let nominal = self.action_scores(profile, Some(CopyForecast::Nominal))?;
        let aware = self.action_scores(profile, Some(CopyForecast::ContentionAware))?;
        let winner = |scores: &[ActionScore]| {
            earliest(scores).map(|s| ForecastWinner {
                worker: s.placement.worker,
                action: s.action,
                predicted_ttft_ns: s.placement.predicted_ttft_ns,
            })
        };
        // Forecast selection changes costs only, never candidate order or admission.
        let exposed = nominal.iter().zip(&aware).any(|(n, a)| {
            matches!(n.action, Action::Transfer { .. })
                && self.workers[n.placement.worker as usize]
                    .longest_copy()
                    .is_some_and(|p| self.has_independent_batch(p))
                && n.placement.predicted_ttft_ns != a.placement.predicted_ttft_ns
        });
        Ok(CopyOpportunity {
            remote_plan: self.workers.iter().any(|w| w.longest_copy().is_some()),
            contested: self.contested_opportunity(),
            exposed,
            nominal: winner(&nominal),
            aware: winner(&aware),
        })
    }

    fn candidates(
        &self,
        worker: WorkerId,
        menu: CopyMenu,
        allow_copy: bool,
    ) -> impl Iterator<Item = Candidate<'_>> {
        let w = &self.workers[worker as usize];
        let local = w.can_admit_local.then(|| Candidate {
            action: if w.cached_tokens > 0
                && self
                    .workers
                    .iter()
                    .all(|other| other.cached_tokens <= w.cached_tokens)
            {
                Action::Wait
            } else {
                Action::Recompute
            },
            cached_tokens: w.cached_tokens,
            copy: None,
        });
        let copies = if allow_copy { w.copy_plans(menu) } else { &[] };
        local.into_iter().chain(copies.iter().map(|plan| Candidate {
            action: Action::Transfer {
                prefix_blocks: plan.prefix_blocks,
            },
            cached_tokens: plan.prefix_blocks * BLOCK_TOKENS,
            copy: Some(plan),
        }))
    }

    fn receipt_ns(
        &self,
        required_batches: &[usize],
        proposed_bytes: u64,
        needs_proposed: bool,
        forecast: CopyForecast,
    ) -> Result<u64, String> {
        let required = required_batches
            .iter()
            .map(|&index| self.transfers[index].remaining_bytes)
            .chain([if needs_proposed { proposed_bytes } else { 0 }]);
        let bytes: u128 = match forecast {
            CopyForecast::Nominal => required.map(u128::from).sum(),
            CopyForecast::ContentionAware => {
                // By the last required finish, every batch has received at most
                // that batch's remaining size in service (equal sharing).
                let last = required.max().unwrap();
                self.transfers
                    .iter()
                    .map(|t| u128::from(last.min(t.remaining_bytes)))
                    .sum::<u128>()
                    + u128::from(last.min(proposed_bytes))
            }
        };
        let ns = bytes
            .checked_mul(1_000_000_000)
            .ok_or("predicted copy duration overflow")?
            .div_ceil(u128::from(self.link_rate.get()));
        u64::try_from(ns).map_err(|_| "predicted copy duration overflow".into())
    }
    /// Estimate unknown demand from completed jobs and this job's emitted
    /// tokens only, bounded by its remaining context.
    pub(crate) fn estimated_remaining_output_tokens(&self, job: &JobView) -> usize {
        let emitted = job.processed_tokens.saturating_sub(job.input_tokens);
        let context = job.processed_tokens.max(job.input_tokens);
        self.mean_output_tokens
            .saturating_sub(emitted)
            .max(1)
            .min(profile::CONTEXT - context)
    }

    pub fn local_scores(&self, p: &Profile) -> Result<Vec<LocalScore>, String> {
        Ok(self
            .action_scores(p, None)?
            .into_iter()
            .map(|s| s.placement)
            .collect())
    }
    /// Score the original longest-only menu (or local actions only).
    pub fn action_scores(
        &self,
        p: &Profile,
        forecast: Option<CopyForecast>,
    ) -> Result<Vec<ActionScore>, String> {
        self.action_scores_with_menu(p, CopyMenu::Longest, forecast)
    }

    /// Score the selected menu from one snapshot using the serial compute estimate.
    /// `None` disables copying for either menu.
    pub fn action_scores_with_menu(
        &self,
        p: &Profile,
        menu: CopyMenu,
        forecast: Option<CopyForecast>,
    ) -> Result<Vec<ActionScore>, String> {
        let mut scores = Vec::new();
        for (worker, view) in [WorkerId::A, WorkerId::B].into_iter().zip(&self.workers) {
            let mut candidates = self.candidates(worker, menu, forecast.is_some()).peekable();
            if candidates.peek().is_none() {
                continue;
            }
            let mut queued_and_active = 0;
            let mut backlog = 0;
            for j in view.schedule.jobs() {
                queued_and_active += 1;
                let context = j.processed_tokens.max(j.input_tokens);
                let remaining = self.estimated_remaining_output_tokens(j);
                let decode = p
                    .decode_ns(&[context])?
                    .checked_mul(remaining as u64)
                    .ok_or("predicted decode duration overflow")?;
                backlog = add_ns(
                    add_ns(backlog, prefill_ns(p, j.processed_tokens, j.input_tokens)?)?,
                    decode,
                )?;
            }
            for candidate in candidates {
                let ready = match (candidate.copy, forecast) {
                    (Some(plan), Some(f)) => {
                        self.receipt_ns(&plan.joined_batches, plan.new_bytes, true, f)?
                    }
                    _ => 0,
                };
                let service = add_ns(
                    prefill_ns(p, candidate.cached_tokens, self.input_tokens)?,
                    p.decode_ns(&[self.input_tokens])?,
                )?;
                scores.push(ActionScore {
                    action: candidate.action,
                    total_prefix_blocks: candidate.cached_tokens / BLOCK_TOKENS,
                    new_copy_bytes: candidate.new_bytes(),
                    joined_batch_count: candidate.copy.map_or(0, |p| p.joined_batches.len()),
                    joined_remaining_bytes: candidate.copy.map_or(0, |p| {
                        p.joined_batches
                            .iter()
                            .map(|&i| u128::from(self.transfers[i].remaining_bytes))
                            .sum()
                    }),
                    predicted_blocks_ready_ns: ready,
                    placement: LocalScore {
                        worker,
                        queued_and_active,
                        predicted_backlog_ns: backlog,
                        predicted_ttft_ns: add_ns(backlog.max(ready), service)?,
                    },
                });
            }
        }
        Ok(scores)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_ignores_own_join_and_keeps_rejections() {
        let block = BlockId(vec![1]);
        let mut view = RouterView {
            observed_at_ns: 0,
            input_tokens: 513,
            workers: std::array::from_fn(|_| WorkerView {
                cached_tokens: 0,
                can_admit_local: false,
                schedule: ScheduleView::default(),
                feasible_cuts: vec![],
                longest_copy_prefix: 0,
            }),
            transfers: vec![TransferView {
                destination: WorkerId::B,
                blocks: vec![block],
                remaining_bytes: 64 << 20,
            }],
            link_rate: NonZeroU64::new(25 << 29).unwrap(),
            mean_output_tokens: 1,
        };
        let profile = Profile::hand_oracle(100);
        let rejected = view.copy_opportunity(&profile).unwrap();
        assert_eq!((rejected.nominal, rejected.aware), (None, None));
        assert!(!rejected.remote_plan && !rejected.contested && !rejected.exposed);
        assert!(!rejected.winner_changed() && !rejected.funnel_flip());

        view.workers[1].longest_copy_prefix = 1;
        view.workers[1].feasible_cuts.push(CopyPlan {
            prefix_blocks: 1,
            resident_blocks: 0,
            suffix_and_first_token_slots: 2,
            new_bytes: 0,
            joined_batches: vec![0],
        });
        let joined = view.copy_opportunity(&profile).unwrap();
        assert!(joined.remote_plan && !joined.contested && !joined.exposed);
        assert_eq!(
            joined.nominal.unwrap().action,
            Action::Transfer { prefix_blocks: 1 }
        );
        assert!(!joined.winner_changed() && !joined.funnel_flip());

        view.transfers.push(TransferView {
            destination: WorkerId::A,
            blocks: vec![BlockId(vec![2])],
            remaining_bytes: 64 << 20,
        });
        let delayed = view.copy_opportunity(&profile).unwrap();
        assert!(delayed.contested && delayed.exposed);
        assert_eq!(
            delayed.aware.unwrap().predicted_ttft_ns - delayed.nominal.unwrap().predicted_ttft_ns,
            5_000_000
        );
        assert!(!delayed.winner_changed() && !delayed.funnel_flip());
    }

    #[test]
    fn diagnostic_observes_a_contested_flip() {
        use WorkerId::*;
        let mut view = RouterView {
            observed_at_ns: 0,
            input_tokens: 6472,
            workers: std::array::from_fn(|_| WorkerView {
                cached_tokens: 0,
                can_admit_local: true,
                schedule: ScheduleView::default(),
                feasible_cuts: vec![],
                longest_copy_prefix: 0,
            }),
            transfers: vec![TransferView {
                destination: A,
                blocks: vec![BlockId(vec![2])],
                remaining_bytes: 384 << 20,
            }],
            link_rate: NonZeroU64::new(25 << 29).unwrap(),
            mean_output_tokens: 1,
        };
        view.workers[1].longest_copy_prefix = 12;
        view.workers[1].feasible_cuts.push(CopyPlan {
            prefix_blocks: 12,
            resident_blocks: 0,
            suffix_and_first_token_slots: 329,
            new_bytes: 768 << 20,
            joined_batches: vec![],
        });
        let opportunity = view.copy_opportunity(&Profile::hand_oracle(100)).unwrap();
        assert!(opportunity.funnel_flip());
        assert_eq!(opportunity.nominal.unwrap().worker, B);
        assert_eq!(
            opportunity.aware.unwrap(),
            ForecastWinner {
                worker: A,
                action: Action::Recompute,
                predicted_ttft_ns: 100_000_000,
            }
        );
    }

    #[test]
    fn tie_keys_keep_worker_order_before_byte_count_and_cut() {
        use WorkerId::{A, B};
        let score = |worker, action, prefix, bytes| ActionScore {
            action,
            total_prefix_blocks: prefix,
            predicted_blocks_ready_ns: 0,
            new_copy_bytes: bytes,
            joined_batch_count: 0,
            joined_remaining_bytes: 0,
            placement: LocalScore {
                worker,
                queued_and_active: 0,
                predicted_backlog_ns: 0,
                predicted_ttft_ns: 100,
            },
        };
        let transfer =
            |w, cut, bytes| score(w, Action::Transfer { prefix_blocks: cut }, cut, bytes);
        let a1 = || transfer(A, 1, 64 << 20);
        let a2 = || transfer(A, 2, 128 << 20);
        let join = |w, cut| transfer(w, cut, 0);
        let local = || score(A, Action::Wait, 1, 0);
        // Deliberately pass the expected winner second to rule out iteration order.
        for (loser, winner) in [
            (a1(), join(B, 1)),               // no new batch before worker ID
            (transfer(B, 1, 64 << 20), a2()), // worker ID before bytes or cut
            (a2(), a1()),                     // fewer new bytes on this worker
            (join(A, 2), local()),            // local before a tied join
            (join(A, 3), join(A, 2)),         // increasing cut on a byte tie
        ] {
            let scores = [loser, winner];
            assert_eq!(earliest(&scores), Some(&scores[1]));
        }
    }
}
