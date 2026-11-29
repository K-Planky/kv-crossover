//! Forced placements in the controlled, single-output-token hand experiment.
use super::*;
use crate::router::Action::*;
use WorkerId::{A, B};
const MS: u64 = 1_000_000;
const TRANSFER: Action = Transfer { prefix_blocks: 12 };

/// Observed TTFT in ns, in map tie order: wait at A, recompute at B, transfer to B.
/// Each trial constructs fresh workers and link; no predicted score selects the winner.
pub fn measure(a_ms: u32, rate: NonZeroU64, contested: bool) -> Result<[u64; 3], String> {
    let run = |worker, action| trial(a_ms, false, rate, contested, worker, action, |_, _| Ok(()));
    Ok([run(A, Wait)?, run(B, Recompute)?, run(B, TRANSFER)?])
}

fn trial(
    a_ms: u32,
    b_busy: bool,
    rate: NonZeroU64,
    contested: bool,
    worker: WorkerId,
    action: Action,
    inspect: impl Fn(&Replay, RequestId) -> Result<(), String>,
) -> Result<u64, String> {
    let p = Profile::hand_oracle(a_ms);
    let row = |id, input: usize, hash| Arrival {
        id: RequestId(id),
        request: TraceRequest {
            arrival_ms: 1,
            input_length: input,
            output_length: 1,
            hash_ids: vec![hash; input.div_ceil(BLOCK_TOKENS)],
        },
    };
    let target = row(3, 6472, 3);
    let shared = BlockId::prompt(&target.request);
    debug_assert_eq!(shared.len(), 12);
    let mut rows = Vec::new();
    let mut warm = vec![(A, shared)];
    // Fully cached background jobs consume a single decode phase of known length.
    for (enabled, dst, job) in [(a_ms > 0, A, row(1, 512, 1)), (b_busy, B, row(2, 1536, 2))] {
        if enabled {
            warm.push((dst, BlockId::prompt(&job.request)));
            rows.push(job);
        }
    }
    rows.push(target);
    let mut r = Replay::new(rows, rate, &p, 48 << 30)?;
    for (dst, blocks) in warm {
        for b in blocks {
            r.receive_after(dst, b, NonZeroU64::MIN)?;
        }
    }
    while let Some(event) = r.step()? {
        match event {
            Event::Arrival(id @ RequestId(1)) => r.enqueue(A, id)?,
            Event::Arrival(id @ RequestId(2)) => r.enqueue(B, id)?,
            Event::Arrival(id) => {
                if contested {
                    // Independent delivery with no logical waiter or subsequent compute work.
                    let blocks: Vec<_> = (1..=12).map(|n| BlockId(vec![9; n])).collect();
                    for b in &blocks {
                        r.workers[A as usize].cache.reserve(b)?;
                    }
                    r.start_copy(CopyBatch {
                        destination: A,
                        blocks,
                        injected: true,
                    });
                }
                inspect(&r, id)?;
                r.place(worker, id, action)?;
            }
            Event::WorkDone(_, Phase::Decode(ids)) if ids.contains(&RequestId(3)) => {
                return Ok(r.now_ns() - MS);
            }
            _ => (),
        }
    }
    Err("controlled replay drained without a first token".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::{CopyForecast::*, earliest};
    #[test]
    fn measured_hand_crossover() {
        let rate = NonZeroU64::new(25 << 29).unwrap();
        for contested in [false, true] {
            assert_eq!(
                measure(100, rate, contested).unwrap(),
                [110, 100, if contested { 130 } else { 70 }].map(|ms| ms * MS)
            );
        }
        assert_eq!(measure(20, rate, false).unwrap()[0], 30 * MS);
        for (a_ms, b_busy, contested) in
            [(100, true, false), (20, false, false), (100, false, true)]
        {
            let observed = trial(a_ms, b_busy, rate, contested, B, TRANSFER, |r, id| {
                let view = r.router_view(id)?;
                let opportunity = view.copy_opportunity(r.profile)?;
                assert!(opportunity.remote_plan);
                assert_eq!(opportunity.contested, contested);
                assert_eq!(opportunity.exposed, contested);
                assert_eq!(opportunity.funnel_flip(), contested);
                for forecast in [Nominal, ContentionAware] {
                    let scores = view.action_scores(r.profile, Some(forecast))?;
                    let slow = contested && forecast == ContentionAware;
                    let transfer = scores.iter().find(|s| s.action == TRANSFER).unwrap();
                    assert_eq!(
                        transfer.placement.predicted_ttft_ns,
                        if slow { 130 } else { 70 } * MS
                    );
                    let best = earliest(&scores).unwrap();
                    let (action, ms) = if a_ms == 20 {
                        (Wait, 30)
                    } else if slow {
                        (Recompute, 100)
                    } else {
                        (TRANSFER, 70)
                    };
                    let winner = if forecast == Nominal {
                        opportunity.nominal
                    } else {
                        opportunity.aware
                    };
                    let winner = winner.unwrap();
                    assert_eq!(
                        (winner.worker, winner.action, winner.predicted_ttft_ns),
                        (best.placement.worker, action, ms * MS)
                    );
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(observed, if contested { 130 } else { 70 } * MS);
        }
    }
}
