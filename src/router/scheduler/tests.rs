use super::*;
use crate::{
    kv::BYTES_PER_TOKEN,
    router::{
        CopyPlan, DispatchedPhase, PendingJobView, ScheduleView, TransferView, WorkerView, earliest,
    },
    workload::RequestId,
};
use std::num::NonZeroU64;

const BLOCK_BYTES: u64 = BLOCK_TOKENS as u64 * BYTES_PER_TOKEN;
const MS: u64 = 1_000_000;

fn view(input_tokens: usize) -> RouterView {
    RouterView {
        observed_at_ns: 1,
        input_tokens,
        workers: std::array::from_fn(|_| WorkerView {
            cached_tokens: 0,
            can_admit_local: true,
            schedule: ScheduleView::default(),
            feasible_cuts: vec![],
            longest_copy_prefix: 0,
        }),
        transfers: vec![],
        link_rate: NonZeroU64::new(BLOCK_BYTES * 100).unwrap(),
        mean_output_tokens: 1,
    }
}

#[test]
fn candidate_copy_changes_aware_waiters_and_preserves_receipt_order() {
    let pending = |id, batches: &[usize]| PendingJobView {
        job: JobView {
            id: RequestId(id),
            input_tokens: BLOCK_TOKENS + id,
            processed_tokens: BLOCK_TOKENS,
        },
        required_batches: batches.to_vec(),
    };
    let mut view = view(2 * BLOCK_TOKENS + 1);
    view.transfers = [2, 4, 1, 2]
        .map(|half_blocks| TransferView {
            destination: WorkerId::B,
            blocks: vec![], // byte remainders alone determine these receipts
            remaining_bytes: half_blocks * BLOCK_BYTES / 2,
        })
        .to_vec();
    // Admission order is deliberately different from batch or request order.
    view.workers[1].schedule.pending = vec![
        pending(3, &[3]),
        pending(2, &[0, 1]),
        pending(4, &[0]),
        pending(1, &[0]),
    ];
    let plan = CopyPlan {
        prefix_blocks: 2,
        resident_blocks: 0,
        suffix_and_first_token_slots: 2,
        new_bytes: BLOCK_BYTES,
        joined_batches: vec![2],
    };
    let local = Candidate {
        action: Action::Recompute,
        cached_tokens: 0,
        copy: None,
    };
    let copy = Candidate {
        action: Action::Transfer { prefix_blocks: 2 },
        cached_tokens: 2 * BLOCK_TOKENS,
        copy: Some(&plan),
    };
    let releases = |candidate, link| {
        let (_, p) = Projection::new(&view, WorkerId::B, candidate, link).unwrap();
        p.waiting
            .into_iter()
            .map(|(ready, j)| (ready.ns / MS, j.input))
            .collect::<Vec<_>>()
    };
    let b = BLOCK_TOKENS;
    use CopyForecast::{ContentionAware, Nominal};
    assert_eq!(
        releases(&local, ContentionAware),
        [
            (0, 2 * b + 1),
            (35, b + 4),
            (35, b + 1),
            (35, b + 3),
            (45, b + 2)
        ]
    );
    // The small joined batch finishes before the candidate's new copy.
    // The two equal old batches finish before the same-tick new batch.
    assert_eq!(
        releases(&copy, ContentionAware),
        [
            (45, b + 4),
            (45, b + 1),
            (45, b + 3),
            (45, 2 * b + 1),
            (55, b + 2)
        ]
    );
    assert_eq!(
        releases(&local, Nominal),
        [
            (0, 2 * b + 1),
            (10, b + 4),
            (10, b + 1),
            (10, b + 3),
            (30, b + 2)
        ]
    );
    assert_eq!(
        releases(&copy, Nominal),
        [
            (10, b + 4),
            (10, b + 1),
            (10, b + 3),
            (15, 2 * b + 1),
            (30, b + 2)
        ]
    );
}

#[test]
fn shared_cap_counts_running_residual_and_falls_back_for_the_whole_arrival() {
    let p = Profile::hand_oracle(100);
    let mut view = view(1);
    let prompt = |id, input_tokens| JobView {
        id: RequestId(id),
        input_tokens,
        processed_tokens: 0,
    };
    view.workers[0].schedule.prefill = (1..=31)
        .map(|id| prompt(id, profile::CONTEXT - 1))
        .chain([prompt(32, 61 * profile::CHUNK)])
        .collect();
    view.workers[1].schedule.prefill = (33..=63)
        .map(|id| prompt(id, profile::CONTEXT - 1))
        .collect();
    view.workers[0].schedule.activity = WorkerActivity::Running(DispatchedPhase {
        started_at_ns: 0,
        shape: PhaseShape::Prefill {
            id: RequestId(1),
            cached_tokens: 0,
            new_tokens: profile::CHUNK,
        },
    });
    let run = |view: &RouterView, compute| {
        view.forecast_actions(&p, CopyMenu::Budgeted, CopyForecast::Nominal, compute)
            .unwrap()
    };
    // Each full-length prompt needs 64 prefill phases and one decode;
    // the short prompt needs 61 + 1, and each focal placement needs 2.
    let exact = run(&view, ComputeForecast::SchedulerAware);
    assert_eq!(exact.projected_phases, 4096);
    assert_eq!(exact.scores.len(), 2);
    assert!(!exact.fell_back_to_serial);
    let serial = run(&view, ComputeForecast::Serial);
    assert_eq!(
        exact.scores[0].predicted_ttft_ns + 1,
        serial.scores[0].predicted_ttft_ns
    );

    view.workers[1].schedule.prefill.push(prompt(64, 1));
    let capped = run(&view, ComputeForecast::SchedulerAware);
    let serial = run(&view, ComputeForecast::Serial);
    assert_eq!(capped.projected_phases, 4096);
    assert!(capped.fell_back_to_serial);
    assert_eq!(capped.scores, serial.scores);
    let legacy = view
        .action_scores_with_menu(&p, CopyMenu::Budgeted, Some(CopyForecast::Nominal))
        .unwrap();
    let best = earliest(&legacy).unwrap();
    let selected = capped.winner().unwrap();
    assert_eq!(
        (selected.worker, selected.action, selected.predicted_ttft_ns),
        (
            best.placement.worker,
            best.action,
            best.placement.predicted_ttft_ns
        )
    );
}
