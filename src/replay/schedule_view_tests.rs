use super::*;
use crate::router::{CopyForecast, CopyMenu, LocalPolicy, earliest};
use WorkerId::{A, B};

const MS: u64 = 1_000_000;
const BUDGET: u64 = 48 << 30;
const RATE: NonZeroU64 = NonZeroU64::new(64 * (1 << 20) * 100).unwrap(); // 10 ms per block

fn at(ns: u64, id: usize, input: usize, output: usize, hash: u64) -> (u64, Arrival) {
    (
        ns,
        Arrival {
            id: RequestId(id),
            request: TraceRequest {
                arrival_ms: ns / MS,
                input_length: input,
                output_length: output,
                hash_ids: vec![hash; input.div_ceil(BLOCK_TOKENS)],
            },
        },
    )
}

fn on_b(view: &RouterView) -> &ScheduleView {
    &view.workers[B as usize].schedule
}

fn job(id: usize, input_tokens: usize, processed_tokens: usize) -> JobView {
    JobView {
        id: RequestId(id),
        input_tokens,
        processed_tokens,
    }
}

#[test]
fn scheduled_dispatch_is_not_running_and_running_batch_stays_fixed() {
    let p = Profile::hand_oracle(100);
    let prefill_done = 11_875_000;
    let decode_done = 15_875_000;
    let run = |observe| {
        let mut r = Replay::at_times(
            vec![
                at(10 * MS, 1, 129, 1, 7),
                at(10 * MS, 2, 1, 1, 7),
                at(11 * MS, 3, 512, 2, 8),
                at(11 * MS, 4, 1, 1, 7),
                at(prefill_done, 5, 512, 2, 8),
                at(12 * MS, 6, 512, 1, 8),
                at(12 * MS, 7, 1, 1, 7),
                at(decode_done, 8, 1, 1, 7),
            ],
            RATE,
            &p,
            BUDGET,
        )
        .unwrap();
        r.receive_after(B, BlockId(vec![8]), NonZeroU64::MIN)
            .unwrap();
        let mut events = Vec::new();
        while let Some(event) = r.step().unwrap() {
            let now = r.now_ns();
            if let Event::Arrival(id) = event {
                if observe {
                    let view = r.router_view(id).unwrap();
                    assert_eq!(r.router_view(id).unwrap(), view);
                    assert_eq!(view.observed_at_ns, now);
                    assert_eq!(view.workers[A as usize].schedule, ScheduleView::default());
                    let schedule = on_b(&view);
                    match id.0 {
                        1 => assert_eq!(schedule.activity, WorkerActivity::Idle),
                        2 => {
                            assert_eq!(schedule.activity, WorkerActivity::DispatchScheduled);
                            assert_eq!(schedule.turn, SchedulerTurn::Decode);
                            assert_eq!(schedule.prefill, [job(1, 129, 0)]);
                        }
                        4 => {
                            let WorkerActivity::Running(phase) = &schedule.activity else {
                                panic!("expected the first prefill chunk in flight");
                            };
                            assert_eq!(phase.started_at_ns, 10 * MS);
                            assert_eq!(
                                phase.shape,
                                PhaseShape::Prefill {
                                    id: RequestId(1),
                                    cached_tokens: 0,
                                    new_tokens: 128,
                                }
                            );
                            assert_eq!(phase.remaining_ns(now, &p), Ok(875_000));
                            assert!(phase.remaining_ns(phase.started_at_ns - 1, &p).is_err());
                            assert_eq!(schedule.prefill, [job(1, 129, 0), job(2, 1, 0)]);
                            assert_eq!(schedule.decode, [job(3, 512, 512)]);
                        }
                        5 => {
                            assert_eq!(schedule.activity, WorkerActivity::DispatchScheduled);
                            assert_eq!(schedule.turn, SchedulerTurn::Decode);
                            assert_eq!(schedule.prefill, [job(1, 129, 128), job(2, 1, 0)]);
                            assert_eq!(schedule.decode, [job(3, 512, 512)]);
                            assert!(matches!(
                                events.last(),
                                Some((
                                    _,
                                    Event::WorkDone(
                                        B,
                                        Phase::Prefill {
                                            id: RequestId(1),
                                            ..
                                        }
                                    )
                                ))
                            ));
                        }
                        7 => {
                            let WorkerActivity::Running(phase) = &schedule.activity else {
                                panic!("expected the first decode batch in flight");
                            };
                            assert_eq!(phase.started_at_ns, prefill_done);
                            assert_eq!(
                                phase.shape,
                                PhaseShape::Decode(
                                    [3, 5]
                                        .map(|id| DecodeStepView {
                                            id: RequestId(id),
                                            context_tokens: 512,
                                        })
                                        .to_vec()
                                )
                            );
                            assert_eq!(phase.remaining_ns(now, &p), Ok(3_875_000));
                            // Job 6 arrived during the decode; it cannot join the running batch.
                            assert_eq!(
                                schedule.decode,
                                [job(3, 512, 512), job(5, 512, 512), job(6, 512, 512)]
                            );
                        }
                        8 => {
                            assert_eq!(schedule.activity, WorkerActivity::DispatchScheduled);
                            assert_eq!(schedule.turn, SchedulerTurn::Prefill);
                            assert_eq!(
                                schedule.decode,
                                [job(6, 512, 512), job(3, 512, 513), job(5, 512, 513)]
                            );
                            assert_eq!(
                                events.last(),
                                Some(&(
                                    decode_done,
                                    Event::WorkDone(
                                        B,
                                        Phase::Decode(vec![RequestId(3), RequestId(5)])
                                    )
                                ))
                            );
                        }
                        _ => (),
                    }
                }
                match id.0 {
                    4 | 7 | 8 => r.reject_current(id),
                    _ => r.enqueue(B, id).unwrap(),
                }
            }
            events.push((now, event));
        }
        events
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn pending_dependencies_and_choices_do_not_reveal_unemitted_outputs() {
    let p = Profile::hand_oracle(100);
    let score_history = |future| {
        let mut r = Replay::at_times(
            vec![
                at(MS, 1, 1, 3, 9),              // completes before the remaining jobs arrive
                at(20 * MS, 2, 512, future, 8),  // running on B until 120 ms
                at(21 * MS, 3, 129, future, 9),  // ready prefill on B
                at(91 * MS, 4, 1537, future, 7), // join the root; two blocks in a new batch
                at(90 * MS, 5, 513, future, 7),  // sends the root; admitted before ID 4
                at(91 * MS, 6, 512, future, 7),  // joins only
                at(92 * MS, 7, 1537, future, 7),
                at(109 * MS, 8, 1537, future, 7), // root batch finishes
                at(120 * MS, 9, 1537, future, 7), // both the decode and the second batch finish
            ],
            RATE,
            &p,
            BUDGET,
        )
        .unwrap();
        for n in 1..=3 {
            r.receive_after(A, BlockId(vec![7; n]), NonZeroU64::MIN)
                .unwrap();
        }
        r.receive_after(B, BlockId(vec![8]), NonZeroU64::MIN)
            .unwrap();
        let pending = |job, batches: &[usize]| PendingJobView {
            job,
            required_batches: batches.to_vec(),
        };
        let mut snapshots = Vec::new();
        while let Some(event) = r.step().unwrap() {
            let Event::Arrival(id) = event else { continue };
            match id.0 {
                1..=3 => r.enqueue(B, id).unwrap(),
                4 => r.transfer(B, id, 3).unwrap(),
                5 | 6 => r.transfer(B, id, 1).unwrap(),
                _ => {
                    let view = r.router_view(id).unwrap();
                    let schedule = on_b(&view);
                    let active = schedule
                        .decode
                        .iter()
                        .find(|j| j.id == RequestId(2))
                        .unwrap();
                    assert_eq!(
                        view.estimated_remaining_output_tokens(active),
                        if id.0 == 9 { 2 } else { 3 }
                    );
                    match id.0 {
                        7 => {
                            assert_eq!(schedule.prefill, [job(3, 129, 0)]);
                            assert_eq!(schedule.decode, [job(2, 512, 512)]);
                            assert_eq!(
                                schedule.pending,
                                [
                                    pending(job(5, 513, 512), &[0]),
                                    pending(job(4, 1537, 1536), &[0, 1]),
                                    pending(job(6, 512, 512), &[0]),
                                ]
                            );
                        }
                        8 => {
                            assert_eq!(
                                view.transfers[0].blocks,
                                [BlockId(vec![7; 2]), BlockId(vec![7; 3])]
                            );
                            assert_eq!(schedule.pending, [pending(job(4, 1537, 1536), &[0])]);
                            assert_eq!(schedule.prefill, [job(3, 129, 0), job(5, 513, 512)]);
                            assert_eq!(schedule.decode, [job(2, 512, 512), job(6, 512, 512)]);
                        }
                        9 => {
                            assert_eq!(schedule.activity, WorkerActivity::DispatchScheduled);
                            assert_eq!(schedule.turn, SchedulerTurn::Prefill);
                            assert_eq!(schedule.decode, [job(6, 512, 512), job(2, 512, 513)]);
                            assert!(view.transfers.is_empty() && schedule.pending.is_empty());
                            assert_eq!(
                                schedule.prefill,
                                [job(3, 129, 0), job(5, 513, 512), job(4, 1537, 1536)]
                            );
                        }
                        _ => unreachable!(),
                    }
                    let local = view.local_scores(&p).unwrap();
                    let local_choices = [LocalPolicy::ShortestQueue, LocalPolicy::CacheAware]
                        .map(|policy| policy.choose(&local));
                    let scores: Vec<_> = [CopyMenu::Longest, CopyMenu::Budgeted]
                        .into_iter()
                        .flat_map(|menu| {
                            [CopyForecast::Nominal, CopyForecast::ContentionAware].map(|forecast| {
                                let scores = view
                                    .action_scores_with_menu(&p, menu, Some(forecast))
                                    .unwrap();
                                let winner =
                                    earliest(&scores).map(|s| (s.placement.worker, s.action));
                                (scores, winner)
                            })
                        })
                        .collect();
                    snapshots.push((view, local, local_choices, scores));
                    r.reject_current(id);
                    if id == RequestId(9) {
                        return snapshots;
                    }
                }
            }
        }
        panic!("missing probe");
    };
    assert_eq!(score_history(2), score_history(444));
}

#[test]
fn delayed_report_uses_sample_tick_after_completion_before_dispatch() {
    let p = Profile::hand_oracle(100);
    let mut r = Replay::with_report_delay(
        vec![at(MS, 1, 1, 1, 7), at(8_875_000, 2, 1, 1, 7)],
        RATE,
        &p,
        BUDGET,
        2 * MS,
    )
    .unwrap();
    while let Some(event) = r.step().unwrap() {
        match event {
            Event::Arrival(id @ RequestId(1)) => r.enqueue(B, id).unwrap(),
            Event::Arrival(id) => {
                let sampled = r.take_sampled_report(id).unwrap();
                assert_eq!(sampled.observed_at_ns, 6_875_000);
                assert_eq!(on_b(&sampled).activity, WorkerActivity::DispatchScheduled);
                assert_eq!(on_b(&sampled).turn, SchedulerTurn::Prefill);
                assert!(on_b(&sampled).decode.is_empty());
                let fresh = r.router_view(id).unwrap();
                assert_eq!(fresh.observed_at_ns, 8_875_000);
                assert_eq!(on_b(&fresh), &ScheduleView::default());
                return;
            }
            _ => (),
        }
    }
    panic!("missing probe");
}
