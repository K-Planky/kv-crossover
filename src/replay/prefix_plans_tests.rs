use super::*;
use crate::{
    ledger::Ledger,
    router::{CopyForecast, CopyMenu, earliest},
};
use WorkerId::{A, B};
use proptest::prelude::*;

const MS: u64 = 1_000_000;
const BLOCK: usize = BLOCK_TOKENS;
const MIB: u64 = 1 << 20;
const RATE: u64 = 64 * MIB * 50; // 20 ms per block, alone.

fn arrival(id: usize, input_length: usize) -> Arrival {
    Arrival {
        id: RequestId(id),
        request: TraceRequest {
            arrival_ms: id as u64 * 10,
            input_length,
            output_length: 1,
            hash_ids: (1..=input_length.div_ceil(BLOCK) as u64).collect(),
        },
    }
}

fn warm(replay: &mut Replay<'_>, worker: WorkerId, blocks: &[BlockId]) {
    for block in blocks {
        replay
            .receive_after(worker, block.clone(), NonZeroU64::MIN)
            .unwrap();
    }
}

fn until_arrival(replay: &mut Replay<'_>, request: usize) -> RequestId {
    let id = RequestId(request);
    loop {
        if replay.step().unwrap().expect("arrival must be published") == Event::Arrival(id) {
            return id;
        }
    }
}

fn cuts(view: &RouterView, worker: WorkerId, menu: CopyMenu) -> Vec<usize> {
    view.workers[worker as usize]
        .copy_plans(menu)
        .iter()
        .map(|p| p.prefix_blocks)
        .collect()
}

fn fragmented_with_batches(profile: &Profile) -> (Replay<'_>, RequestId) {
    let probe = arrival(3, 8 * BLOCK + 128);
    let blocks = BlockId::prompt(&probe.request);
    let mut replay = Replay::new(
        vec![arrival(1, 3 * BLOCK), arrival(2, 4 * BLOCK), probe],
        NonZeroU64::new(RATE).unwrap(),
        profile,
        48 << 30,
    )
    .unwrap();
    // B has block 5 despite holes at 2–4. Block 7 has a hash mismatch on A;
    // even a separately resident block 8 must not extend through that hole.
    warm(&mut replay, A, &blocks[..4]);
    warm(&mut replay, A, &[blocks[5].clone(), blocks[7].clone()]);
    let mut mismatch = blocks[6].clone();
    mismatch.0[0] = 99; // same final hash as block 7, different ancestry
    warm(&mut replay, A, &[mismatch]);
    warm(&mut replay, B, &[blocks[0].clone(), blocks[4].clone()]);
    let first = until_arrival(&mut replay, 1);
    replay.transfer(B, first, 3).unwrap(); // physical batch: blocks 2 and 3
    let second = until_arrival(&mut replay, 2);
    replay.transfer(B, second, 4).unwrap(); // joins and starts block 4
    let id = until_arrival(&mut replay, 3);
    (replay, id)
}

#[test]
fn menus_match_fresh_forced_cuts_with_fragments_and_multiple_batches() {
    let profile = Profile::hand_oracle(100);
    let (replay, id) = fragmented_with_batches(&profile);
    let view = replay.router_view(id).unwrap();
    assert_eq!(view.workers[B as usize].cached_tokens, BLOCK);
    assert_eq!(cuts(&view, A, CopyMenu::Longest), [6]);
    assert_eq!(cuts(&view, B, CopyMenu::Longest), [6]);
    assert_eq!(cuts(&view, A, CopyMenu::Budgeted), [5, 6]);
    assert_eq!(cuts(&view, B, CopyMenu::Budgeted), [2, 3, 4, 5, 6]);
    assert_eq!(view.transfers.len(), 2);
    assert_eq!(view.transfers[0].remaining_bytes, 80 * MIB);
    assert_eq!(view.transfers[1].remaining_bytes, 48 * MIB);
    let plans = view.workers[B as usize].copy_plans(CopyMenu::Budgeted);
    for (plan, (private, resident, new_bytes, batches)) in plans.iter().zip([
        (3201, 1, 0, &[0][..]),
        (2689, 1, 0, &[0][..]),
        (2177, 1, 0, &[0, 1][..]),
        (1665, 2, 0, &[0, 1][..]),
        (1153, 2, 64 * MIB, &[0, 1][..]),
    ]) {
        assert_eq!(plan.suffix_and_first_token_slots, private);
        assert_eq!(plan.resident_blocks, resident);
        assert_eq!(plan.new_bytes, new_bytes);
        assert_eq!(plan.joined_batches, batches);
    }

    for worker in [A, B] {
        let options = &view.workers[worker as usize];
        for cut in (options.cached_tokens / BLOCK + 1)..=8 {
            let (mut forced, id) = fragmented_with_batches(&profile);
            assert_eq!(forced.router_view(id).unwrap(), view);
            let before = [A, B].map(|w| forced.used_kv_tokens(w));
            let plan = options
                .copy_plans(CopyMenu::Budgeted)
                .iter()
                .find(|p| p.prefix_blocks == cut);
            let result = forced.transfer(worker, id, cut);
            let Some(plan) = plan else {
                assert!(result.unwrap_err().contains("unavailable for transfer"));
                assert_eq!([A, B].map(|w| forced.used_kv_tokens(w)), before);
                assert_eq!(forced.router_view(id).unwrap(), view);
                continue;
            };
            result.unwrap();
            assert_eq!(
                forced.used_kv_tokens(worker) - before[worker as usize],
                plan.suffix_and_first_token_slots + plan.new_bytes / BYTES_PER_TOKEN
            );
            let mut first_token = false;
            while let Some(event) = forced.step().unwrap() {
                if let Event::WorkDone(dst, Phase::Decode(ids)) = event
                    && ids.contains(&id)
                {
                    assert_eq!(dst, worker);
                    first_token = true;
                }
            }
            assert!(first_token, "{worker:?} cut {cut}");
            assert_eq!(
                forced.delivered_bytes(),
                u128::from(192 * MIB + plan.new_bytes)
            );
        }
    }
}

#[test]
fn scored_cuts_distinguish_whole_joined_work_from_new_bytes() {
    let profile = Profile::hand_oracle(100);
    let (replay, id) = fragmented_with_batches(&profile);
    let view = replay.router_view(id).unwrap();
    for (forecast, first_ready_ms) in [
        (CopyForecast::Nominal, 25),
        (CopyForecast::ContentionAware, 40),
    ] {
        let scores = view
            .action_scores_with_menu(&profile, CopyMenu::Budgeted, Some(forecast))
            .unwrap();
        for (cut, new_bytes, joins, joined_mib, ready_ms) in [
            // Cut 2 needs only one block of the 80 MiB remaining batch. Aware
            // includes the independent 48 MiB batch, but it isn't joined yet.
            (2, 0, 1, 80, first_ready_ms),
            (4, 0, 2, 128, 40),
            (6, 64 * MIB, 2, 128, 60),
        ] {
            let s = scores
                .iter()
                .find(|s| {
                    s.placement.worker == B && s.action == Action::Transfer { prefix_blocks: cut }
                })
                .unwrap();
            assert_eq!(s.total_prefix_blocks, cut);
            assert_eq!(s.new_copy_bytes, new_bytes);
            assert_eq!(s.joined_batch_count, joins);
            assert_eq!(s.joined_remaining_bytes, joined_mib * u128::from(MIB));
            assert_eq!(s.predicted_blocks_ready_ns, ready_ms * MS);
        }
    }
}

proptest! {
    #[test]
    fn expanding_the_menu_keeps_legacy_scores_and_never_raises_the_minimum(
        a_depth in 0..=15usize,
        b_depth in 0..=15usize,
        rate in (1u64 << 27)..=(1u64 << 36),
        capacity in (15 * BLOCK as u64)..=(2 * profile::CONTEXT as u64),
    ) {
        let probe = arrival(1, 15 * BLOCK + 128);
        let blocks = BlockId::prompt(&probe.request);
        let profile = Profile::hand_oracle(100);
        let mut replay = Replay::new(vec![probe], NonZeroU64::new(rate).unwrap(), &profile,
            capacity * BYTES_PER_TOKEN).unwrap();
        warm(&mut replay, A, &blocks[..a_depth]);
        warm(&mut replay, B, &blocks[..b_depth]);
        let id = until_arrival(&mut replay, 1);
        let view = replay.router_view(id).unwrap();
        for forecast in [Some(CopyForecast::Nominal), Some(CopyForecast::ContentionAware), None] {
            let longest = view.action_scores(&profile, forecast).unwrap();
            let budgeted = view.action_scores_with_menu(&profile, CopyMenu::Budgeted, forecast).unwrap();
            prop_assert!(longest.iter().all(|s| budgeted.contains(s)));
            if let Some(baseline) = earliest(&longest) {
                prop_assert!(earliest(&budgeted).unwrap().placement.predicted_ttft_ns
                    <= baseline.placement.predicted_ttft_ns);
            }
            if forecast.is_none() {
                prop_assert_eq!(budgeted, longest);
            }
        }
    }
}

#[test]
fn exact_capacity_can_fit_a_longer_join_when_the_first_cut_cannot() {
    let profile = Profile::hand_oracle(100);
    // The initial job reserves 1537 slots, including its incoming 3 blocks.
    // For the probe, cut 1 needs 514 extra slots; cut 2 needs exactly 2.
    for (extra_slots, cut, fits) in [(2, 1, false), (1, 2, false), (2, 2, true)] {
        let first = arrival(1, 3 * BLOCK);
        let blocks = BlockId::prompt(&first.request);
        let capacity = 1537 + extra_slots;
        let mut replay = Replay::new(
            vec![first, arrival(2, 2 * BLOCK + 1)],
            NonZeroU64::new(RATE).unwrap(),
            &profile,
            capacity * BYTES_PER_TOKEN,
        )
        .unwrap();
        warm(&mut replay, A, &blocks);
        let id = until_arrival(&mut replay, 1);
        replay.transfer(B, id, 3).unwrap();
        let id = until_arrival(&mut replay, 2);
        let view = replay.router_view(id).unwrap();
        assert!(!view.workers[B as usize].can_admit_local);
        let expected = if extra_slots == 2 { &[2][..] } else { &[] };
        for menu in [CopyMenu::Longest, CopyMenu::Budgeted] {
            assert_eq!(cuts(&view, B, menu), expected);
        }
        assert_eq!(replay.used_kv_tokens(B), 1537);
        let result = replay.transfer(B, id, cut);
        if !fits {
            assert!(result.unwrap_err().contains("insufficient KV"));
            assert_eq!(replay.used_kv_tokens(B), 1537);
            assert_eq!(replay.router_view(id).unwrap(), view);
            continue;
        }
        result.unwrap();
        assert_eq!(replay.used_kv_tokens(B), capacity);
        let plan = &view.workers[B as usize].copy_plans(CopyMenu::Budgeted)[0];
        assert_eq!((plan.new_bytes, plan.suffix_and_first_token_slots), (0, 2));
        assert_eq!(plan.joined_batches, [0]);
        assert_eq!(view.transfers[0].remaining_bytes, 160 * MIB);
        // Cut 2 joins a 3-block batch. All receipts arrive at 70 ms,
        // not on the earlier ticks at which individual blocks could fit.
        for block in blocks {
            assert_eq!(replay.step().unwrap(), Some(Event::BlockReceived(B, block)));
            assert_eq!(replay.now_ns(), 70 * MS);
        }
        assert_eq!(replay.delivered_bytes(), u128::from(192 * MIB));
        assert_eq!(replay.used_kv_tokens(B), capacity);
        assert_eq!(replay.workers[B as usize].prompts.front().unwrap().id, id);
    }
}

#[test]
fn partial_tail_and_untracked_incoming_do_not_make_copy_plans() {
    let profile = Profile::hand_oracle(100);
    let probe = arrival(2, 2 * BLOCK + 1);
    let blocks = BlockId::prompt(&probe.request);
    let mut replay = Replay::new(
        vec![arrival(1, BLOCK - 1), probe],
        NonZeroU64::new(RATE).unwrap(),
        &profile,
        48 << 30,
    )
    .unwrap();
    warm(&mut replay, A, &blocks);
    warm(&mut replay, B, &blocks[1..]);
    // Synthetic delivery has no physical batch or waiter list to join.
    replay
        .receive_after(B, blocks[0].clone(), NonZeroU64::new(30 * MS).unwrap())
        .unwrap();
    let id = until_arrival(&mut replay, 1);
    let view = replay.router_view(id).unwrap();
    for w in &view.workers {
        assert_eq!(w.cached_tokens, 0);
        assert!(w.can_admit_local);
        assert!(w.copy_plans(CopyMenu::Budgeted).is_empty());
    }
    assert!(
        replay
            .transfer(B, id, 1)
            .unwrap_err()
            .contains("unsupported transfer prefix")
    );
    replay.enqueue(A, id).unwrap();
    let id = until_arrival(&mut replay, 2);
    let view = replay.router_view(id).unwrap();
    assert!(view.transfers.is_empty());
    assert!(cuts(&view, B, CopyMenu::Budgeted).is_empty());
    assert!(
        replay
            .transfer(B, id, 1)
            .unwrap_err()
            .contains("unavailable for transfer")
    );
}

#[test]
fn stale_admission_uses_the_selected_menu_without_rerouting() {
    let profile = Profile::hand_oracle(100);
    for (menu, late_on, completed) in [
        (CopyMenu::Longest, A, false),
        (CopyMenu::Budgeted, A, true),
        (CopyMenu::Budgeted, B, false),
    ] {
        let probe = arrival(2, 2 * BLOCK + 1);
        let blocks = BlockId::prompt(&probe.request);
        let mut timed = Vec::new();
        if late_on == B {
            // Starts at 6 ms, so a physical receipt makes the old cut local at 26 ms.
            timed.push((6 * MS, arrival(1, BLOCK)));
        }
        timed.push((29 * MS, probe));
        let mut replay = Replay::with_report_delay(
            timed,
            NonZeroU64::new(RATE).unwrap(),
            &profile,
            48 << 30,
            5 * MS,
        )
        .unwrap();
        warm(&mut replay, A, &blocks[..1]);
        if late_on == A {
            // The 24 ms sample sees only cut 1, but by 29 ms cut 2 also fits.
            replay
                .receive_after(A, blocks[1].clone(), NonZeroU64::new(26 * MS).unwrap())
                .unwrap();
        }
        let ledger = Ledger::drain_observed_with_menu(
            replay,
            menu,
            |_, sampled| {
                assert_eq!(cuts(sampled, B, menu), [1]);
                Ok(Some((B, Action::Transfer { prefix_blocks: 1 })))
            },
            |_, _| {},
        )
        .unwrap();
        let mut csv = Vec::new();
        ledger.write_csv(&mut csv).unwrap();
        let mut csv = csv::Reader::from_reader(&csv[..]);
        let record = csv.records().last().unwrap().unwrap();
        assert_eq!(&record[0], "2");
        let expected = if completed {
            ["B", "transfer", "completed"]
        } else {
            ["", "", "rejected"]
        };
        assert_eq!(record.iter().skip(1).take(3).collect::<Vec<_>>(), expected);
        let bytes = ledger
            .summarize(0..30 * MS, u64::MAX, u64::MAX)
            .unwrap()
            .run_delivered_bytes;
        assert_eq!(
            bytes,
            u128::from(completed || late_on == B) * 64 * u128::from(MIB)
        );
    }
}
