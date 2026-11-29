//! Bounded first-token projection from one arrival observation. No live replay state.
use super::{
    Action, Candidate, CopyForecast, CopyMenu, JobView, PhaseShape, RouterView, SchedulerTurn,
    WorkerActivity, add_ns, rank,
};
use crate::{
    BLOCK_TOKENS,
    profile::{self, Profile},
    replay::WorkerId,
};
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

pub const PROJECTED_PHASE_CAP: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComputeForecast {
    Serial,
    SchedulerAware,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PlacementForecast {
    pub worker: WorkerId,
    pub action: Action,
    pub total_prefix_blocks: usize,
    pub new_copy_bytes: u64,
    pub predicted_blocks_ready_ns: u64,
    pub predicted_ttft_ns: u64,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct DecisionForecast {
    pub scores: Vec<PlacementForecast>,
    /// Across all attempted placements, including any in-progress residuals.
    pub projected_phases: usize,
    /// True only when another phase was needed and all scores were replaced.
    pub fell_back_to_serial: bool,
}
impl PlacementForecast {
    fn rank_key(&self) -> (u64, bool, WorkerId, u64, bool, usize) {
        rank(
            self.predicted_ttft_ns,
            self.worker,
            self.action,
            self.new_copy_bytes,
            self.total_prefix_blocks,
        )
    }
}
impl DecisionForecast {
    pub fn winner(&self) -> Option<&PlacementForecast> {
        self.scores.iter().min_by_key(|s| s.rank_key())
    }

    /// Best first, using the same tie-breaks as the actual routing decision.
    pub fn into_ranked(mut self) -> Vec<PlacementForecast> {
        self.scores.sort_by_key(PlacementForecast::rank_key);
        self.scores
    }
}

impl RouterView {
    /// Score a whole arrival with the chosen compute and link forecasts.
    /// A scheduler projection that needs one more phase than the shared cap
    /// discards all projected scores and returns a serial decision and work log.
    pub fn forecast_actions(
        &self,
        profile: &Profile,
        menu: CopyMenu,
        link: CopyForecast,
        compute: ComputeForecast,
    ) -> Result<DecisionForecast, String> {
        let mut projected_phases = 0;
        if compute == ComputeForecast::SchedulerAware {
            let mut scores = Vec::new();
            'arrival: {
                for worker in [WorkerId::A, WorkerId::B] {
                    for candidate in self.candidates(worker, menu, true) {
                        let (ready_ns, mut projection) =
                            Projection::new(self, worker, &candidate, link)?;
                        let Some(ttft_ns) =
                            projection.first_token(profile, &mut projected_phases)?
                        else {
                            break 'arrival;
                        };
                        scores.push(PlacementForecast {
                            worker,
                            action: candidate.action,
                            total_prefix_blocks: candidate.cached_tokens / BLOCK_TOKENS,
                            new_copy_bytes: candidate.new_bytes(),
                            predicted_blocks_ready_ns: ready_ns,
                            predicted_ttft_ns: ttft_ns,
                        });
                    }
                }
                return Ok(DecisionForecast {
                    scores,
                    projected_phases,
                    fell_back_to_serial: false,
                });
            }
        }
        let scores = self
            .action_scores_with_menu(profile, menu, Some(link))?
            .into_iter()
            .map(|s| PlacementForecast {
                worker: s.placement.worker,
                action: s.action,
                total_prefix_blocks: s.total_prefix_blocks,
                new_copy_bytes: s.new_copy_bytes,
                predicted_blocks_ready_ns: s.predicted_blocks_ready_ns,
                predicted_ttft_ns: s.placement.predicted_ttft_ns,
            })
            .collect();
        Ok(DecisionForecast {
            scores,
            projected_phases,
            fell_back_to_serial: compute == ComputeForecast::SchedulerAware,
        })
    }

    /// Nominal predicts serial delivery of just the dependencies in start order.
    fn ready_at(
        &self,
        batches: &[usize],
        new_bytes: u64,
        needs_new: bool,
        link: CopyForecast,
    ) -> Result<ReadyAt, String> {
        let needs_new = needs_new && new_bytes != 0;
        let ns = self.receipt_ns(batches, new_bytes, needs_new, link)?;
        if needs_new
            && (link == CopyForecast::Nominal || self.receipt_ns(&[], new_bytes, true, link)? == ns)
        {
            return Ok(ReadyAt {
                ns,
                batch_index: self.transfers.len(),
            });
        }
        for &index in batches.iter().rev() {
            if link == CopyForecast::Nominal
                || self.receipt_ns(&[index], new_bytes, false, link)? == ns
            {
                return Ok(ReadyAt {
                    ns,
                    batch_index: index,
                });
            }
        }
        Err("scheduler forecast: missing required receipt".into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct ReadyAt {
    ns: u64,
    // Tie-break by start order of the last required batch.
    batch_index: usize,
}

struct Job {
    input: usize,
    context: usize,
    output_left: usize,
    proposed: bool,
}

#[derive(Clone, Copy)]
enum Phase {
    Prefill(usize), // new tokens
    Decode(usize),  // batch length
}
impl Phase {
    fn from_shape(shape: &PhaseShape) -> Self {
        match shape {
            PhaseShape::Prefill { new_tokens, .. } => Self::Prefill(*new_tokens),
            PhaseShape::Decode(batch) => Self::Decode(batch.len()),
        }
    }
}

struct Projection<'a> {
    observed_at_ns: u64,
    activity: &'a WorkerActivity,
    prefill: VecDeque<Job>,
    decode: VecDeque<Job>,
    waiting: VecDeque<(ReadyAt, Job)>,
    turn: SchedulerTurn,
}
impl<'a> Projection<'a> {
    fn new(
        view: &'a RouterView,
        worker: WorkerId,
        candidate: &Candidate<'_>,
        link: CopyForecast,
    ) -> Result<(u64, Self), String> {
        let schedule = &view.workers[worker as usize].schedule;
        let observed_job = |j: &JobView| Job {
            input: j.input_tokens,
            context: j.processed_tokens,
            output_left: view.estimated_remaining_output_tokens(j),
            proposed: false,
        };
        let new_bytes = candidate.new_bytes();
        let mut waiting = Vec::new();
        for p in &schedule.pending {
            let ready = view.ready_at(&p.required_batches, new_bytes, false, link)?;
            waiting.push((ready, observed_job(&p.job)));
        }
        let ready = match candidate.copy {
            Some(plan) => view.ready_at(&plan.joined_batches, new_bytes, true, link)?,
            None => ReadyAt::default(),
        };
        waiting.push((
            ready,
            Job {
                input: view.input_tokens,
                context: candidate.cached_tokens,
                output_left: 1,
                proposed: true,
            },
        ));
        // Stable: when tied on the final batch, keep waiter admission order.
        waiting.sort_by_key(|(ready, _)| *ready);
        Ok((
            ready.ns,
            Self {
                observed_at_ns: view.observed_at_ns,
                activity: &schedule.activity,
                prefill: schedule.prefill.iter().map(observed_job).collect(),
                decode: schedule.decode.iter().map(observed_job).collect(),
                waiting: waiting.into(),
                turn: schedule.turn,
            },
        ))
    }

    fn publish_ready(&mut self, ready_by: impl Fn(u64) -> bool) {
        while self
            .waiting
            .front()
            .is_some_and(|(ready, _)| ready_by(ready.ns))
        {
            let (_, job) = self.waiting.pop_front().unwrap();
            if job.context == job.input {
                self.decode.push_back(job);
            } else {
                self.prefill.push_back(job);
            }
        }
    }

    fn next_phase(&self) -> Option<Phase> {
        if (self.turn == SchedulerTurn::Prefill || self.decode.is_empty())
            && let Some(j) = self.prefill.front()
        {
            return Some(Phase::Prefill((j.input - j.context).min(profile::CHUNK)));
        }
        (!self.decode.is_empty()).then(|| Phase::Decode(self.decode.len().min(profile::BATCH)))
    }

    fn duration_ns(&self, phase: Phase, profile: &Profile) -> Result<u64, String> {
        match phase {
            Phase::Prefill(new) => profile.prefill_ns(self.prefill[0].context, new),
            Phase::Decode(count) => {
                let mut contexts = [0; profile::BATCH];
                for (slot, j) in contexts.iter_mut().zip(&self.decode).take(count) {
                    *slot = j.context;
                }
                profile.decode_ns(&contexts[..count])
            }
        }
    }

    /// Publish the phase result, returning true only for the proposal's first token.
    fn complete(&mut self, phase: Phase) -> bool {
        match phase {
            Phase::Prefill(new) => {
                let front = self.prefill.front_mut().unwrap();
                front.context += new;
                if front.context == front.input {
                    self.decode.push_back(self.prefill.pop_front().unwrap());
                }
                self.turn = SchedulerTurn::Decode;
            }
            Phase::Decode(count) => {
                for _ in 0..count {
                    let mut j = self.decode.pop_front().unwrap();
                    if j.proposed {
                        return true;
                    }
                    if j.output_left > 1 {
                        j.context += 1;
                        j.output_left -= 1;
                        self.decode.push_back(j);
                    }
                }
                self.turn = SchedulerTurn::Prefill;
            }
        }
        false
    }

    fn first_token(
        &mut self,
        profile: &Profile,
        phases: &mut usize,
    ) -> Result<Option<u64>, String> {
        let mut now = 0;
        let mut running = match self.activity {
            WorkerActivity::Running(phase) => Some(phase),
            WorkerActivity::Idle | WorkerActivity::DispatchScheduled => None,
        };
        loop {
            let active = running.take();
            let phase = if let Some(r) = active {
                Phase::from_shape(&r.shape)
            } else {
                // Work completed at `now` was already published; apply tied
                // receipts before picking a batch or a prompt to run next.
                self.publish_ready(|ready| ready <= now);
                let Some(phase) = self.next_phase() else {
                    self.turn = SchedulerTurn::Decode; // executor resets its turn on idle
                    let (ready, _) = self
                        .waiting
                        .front()
                        .ok_or("scheduler forecast lost the proposal")?;
                    now = ready.ns;
                    continue;
                };
                phase
            };
            if *phases == PROJECTED_PHASE_CAP {
                return Ok(None);
            }
            *phases += 1;
            let duration = match active {
                Some(r) => r.remaining_ns(self.observed_at_ns, profile)?,
                None => self.duration_ns(phase, profile)?,
            };
            let end = add_ns(now, duration)?;
            // A receipt inside a phase joins the queue ahead of the jobs
            // released or rotated at completion, but cannot change the batch.
            self.publish_ready(|ready| ready < end);
            if self.complete(phase) {
                return Ok(Some(end));
            }
            now = end;
        }
    }
}
