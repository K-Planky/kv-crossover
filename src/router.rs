//! Arrival-time observations and placement rules. No trace rows or event heap.
use crate::BLOCK_TOKENS;
use crate::{
    profile::{self, Profile},
    replay::{BlockId, WorkerId},
};
use std::num::NonZeroU64;

#[derive(Debug, PartialEq, Eq)]
pub struct RouterView {
    pub input_tokens: usize,
    pub workers: [WorkerView; 2], // A, B
    pub transfers: Vec<TransferView>,
    pub(crate) link_rate: NonZeroU64,
    pub(crate) mean_output_tokens: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct TransferView {
    pub destination: WorkerId,
    pub blocks: Vec<BlockId>,
    pub remaining_bytes: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub struct WorkerView {
    pub cached_tokens: usize,
    pub can_admit_local: bool,
    pub(crate) jobs: Vec<JobView>,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyMenu {
    Longest,
    Budgeted,
}
#[derive(Debug, PartialEq, Eq)]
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
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct JobView {
    pub input: usize,
    pub processed: usize,
}

#[derive(Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyForecast {
    Nominal,
    ContentionAware,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    Recompute,
    Transfer { prefix_blocks: usize },
}
#[derive(Debug, PartialEq, Eq)]
pub struct ActionScore {
    pub action: Action,
    pub placement: LocalScore,
    pub new_copy_bytes: u64,
    pub predicted_blocks_ready_ns: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForecastWinner {
    pub worker: WorkerId,
    pub action: Action,
    pub predicted_ttft_ns: u64,
}

#[derive(Debug, PartialEq, Eq)]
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

pub fn earliest(scores: &[ActionScore]) -> Option<&ActionScore> {
    scores.iter().min_by_key(|s| {
        (
            s.placement.predicted_ttft_ns,
            s.new_copy_bytes != 0,
            s.placement.worker,
        )
    })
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

    fn blocks_ready_ns(&self, plan: &CopyPlan, forecast: CopyForecast) -> Result<u64, String> {
        let required = plan
            .joined_batches
            .iter()
            .map(|&index| self.transfers[index].remaining_bytes)
            .chain([plan.new_bytes]);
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
                    + u128::from(plan.new_bytes)
            }
        };
        let ns = bytes
            .checked_mul(1_000_000_000)
            .ok_or("predicted copy duration overflow")?
            .div_ceil(u128::from(self.link_rate.get()));
        u64::try_from(ns).map_err(|_| "predicted copy duration overflow".into())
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
        let mut scores = Vec::new();
        let longest = self.workers.iter().map(|w| w.cached_tokens).max().unwrap();
        for (worker, view) in [WorkerId::A, WorkerId::B].into_iter().zip(&self.workers) {
            let copy = view.longest_copy();
            if !view.can_admit_local && (forecast.is_none() || copy.is_none()) {
                continue;
            }
            let mut backlog = 0;
            for j in &view.jobs {
                let emitted = j.processed.saturating_sub(j.input);
                let context = j.processed.max(j.input);
                let remaining = self
                    .mean_output_tokens
                    .saturating_sub(emitted)
                    .max(1)
                    .min(profile::CONTEXT - context);
                let decode = p
                    .decode_ns(&[context])?
                    .checked_mul(remaining as u64)
                    .ok_or("predicted decode duration overflow")?;
                backlog = add_ns(
                    add_ns(backlog, prefill_ns(p, j.processed, j.input)?)?,
                    decode,
                )?;
            }
            let mut score = |action, cached, ready, new_copy_bytes| -> Result<(), String> {
                let service = add_ns(
                    prefill_ns(p, cached, self.input_tokens)?,
                    p.decode_ns(&[self.input_tokens])?,
                )?;
                scores.push(ActionScore {
                    action,
                    new_copy_bytes,
                    predicted_blocks_ready_ns: ready,
                    placement: LocalScore {
                        worker,
                        queued_and_active: view.jobs.len(),
                        predicted_backlog_ns: backlog,
                        predicted_ttft_ns: add_ns(backlog.max(ready), service)?,
                    },
                });
                Ok(())
            };
            if view.can_admit_local {
                let action = if view.cached_tokens > 0 && view.cached_tokens == longest {
                    Action::Wait
                } else {
                    Action::Recompute
                };
                score(action, view.cached_tokens, 0, 0)?;
            }
            if let (Some(f), Some(plan)) = (forecast, copy) {
                score(
                    Action::Transfer {
                        prefix_blocks: plan.prefix_blocks,
                    },
                    plan.prefix_blocks * BLOCK_TOKENS,
                    self.blocks_ready_ns(plan, f)?,
                    plan.new_bytes,
                )?;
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
            input_tokens: 513,
            workers: std::array::from_fn(|_| WorkerView {
                cached_tokens: 0,
                can_admit_local: false,
                jobs: vec![],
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
    fn ties_prefer_no_new_batch_then_worker_id() {
        let score = |worker, bytes| ActionScore {
            action: Action::Transfer { prefix_blocks: 1 },
            predicted_blocks_ready_ns: 0,
            new_copy_bytes: bytes,
            placement: LocalScore {
                worker,
                queued_and_active: 0,
                predicted_backlog_ns: 0,
                predicted_ttft_ns: 100,
            },
        };
        use WorkerId::*;
        let mut view = RouterView {
            input_tokens: 6472,
            workers: std::array::from_fn(|_| WorkerView {
                cached_tokens: 0,
                can_admit_local: true,
                jobs: vec![],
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

        assert_eq!(
            earliest(&[score(A, 1), score(B, 0)])
                .unwrap()
                .placement
                .worker,
            B
        );
        assert_eq!(
            earliest(&[score(B, 0), score(A, 0)])
                .unwrap()
                .placement
                .worker,
            A
        );
    }
}
