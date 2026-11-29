use super::*;
use crate::kv::BYTES_PER_TOKEN;
use WorkerId::{A, B};

#[test]
fn registered_arrivals_match_the_recipe_including_partial_tails() {
    for (seed, families) in [
        (11, [1, 1, 1, 2, 2, 2, 3, 3, 3]),
        (23, [2, 2, 2, 3, 3, 3, 1, 1, 1]),
        (47, [3, 3, 3, 1, 1, 1, 2, 2, 2]),
    ] {
        let w = Workload::new(seed).unwrap();
        let rows = w.arrivals();
        assert!(rows.iter().map(|a| a.id.0).eq(1..=16));
        assert!(rows.iter().map(|a| a.request.arrival_ms).eq([
            0, 1_000, 2_000, 3_000, 4_000, 4_900, 4_900, 5_000, 5_000, 5_025, 5_500, 5_500, 5_525,
            6_000, 6_000, 6_025,
        ]));
        assert!(
            rows.iter()
                .map(|a| (a.request.input_length, a.request.output_length))
                .eq([
                    (6144, 1),
                    (6144, 1),
                    (6144, 1),
                    (6144, 1),
                    (512, 1),
                    (8065, 64),
                    (512, 256),
                    (6472, 96),
                    (6528, 64),
                    (6592, 32),
                    (6472, 96),
                    (6528, 64),
                    (6592, 32),
                    (6472, 96),
                    (6528, 64),
                    (6592, 32),
                ])
        );
        for (i, a) in rows[..4].iter().enumerate() {
            let f = (i + 1) as u64;
            assert!(
                a.request
                    .hash_ids
                    .iter()
                    .copied()
                    .eq(100 * f + 1..=100 * f + 12)
            );
        }
        assert_eq!(rows[4].request.hash_ids, [900_001]);
        assert!(
            rows[5]
                .request
                .hash_ids
                .iter()
                .copied()
                .eq(910_001..=910_016)
        );
        assert_eq!(rows[6].request.hash_ids, [900_001]);
        for (i, (a, family)) in rows[7..].iter().zip(families).enumerate() {
            assert!(
                a.request
                    .full_blocks()
                    .copied()
                    .eq(100 * family + 1..=100 * family + 12)
            );
            assert_eq!(a.request.hash_ids[12], 100 * family + 13 + (i % 3) as u64);
            assert_eq!(a.request.hash_ids.len(), 13);
            assert!(profile::supported(&a.request));
        }
        assert_eq!(Workload::measured_ns(), 5_000_000_000..8_000_000_000);
    }
    assert!(Workload::new(27).is_err());
}

#[test]
fn injected_copy_reservations_are_atomic_and_unjoined_receipts_release_pins() {
    let profile = Profile::hand_oracle(0);
    let mut r = Replay::new(
        Vec::new(),
        NonZeroU64::new(1 << 30).unwrap(),
        &profile,
        128 << 20,
    )
    .unwrap();
    let blocks = vec![BlockId(vec![1]), BlockId(vec![1, 2])];
    let unrelated = BlockId(vec![3]);
    for b in &blocks {
        r.receive_after(A, b.clone(), NonZeroU64::MIN).unwrap();
        assert_eq!(r.step().unwrap(), Some(Event::BlockReceived(A, b.clone())));
    }
    // Reject a resident-prefix miss, duplicates, and a batch that cannot
    // fit because an unrelated incoming reservation can't be evicted.
    r.receive_after(B, unrelated.clone(), NonZeroU64::MIN)
        .unwrap();
    let before = format!("{:?}", r.workers);
    for invalid in [
        vec![unrelated.clone()],
        vec![blocks[0].clone(); 2],
        blocks.clone(),
    ] {
        assert!(r.inject_copy(B, invalid).is_err());
        assert_eq!(format!("{:?}", r.workers), before);
        assert!(r.link.next_finish().unwrap().is_none() && r.waiters.is_empty());
    }
    assert_eq!(
        r.step().unwrap(),
        Some(Event::BlockReceived(B, unrelated.clone()))
    );
    let start = r.now_ns();
    r.inject_copy(B, blocks.clone()).unwrap();
    assert_eq!(r.used_kv_tokens(B), 2 * 512);
    assert!(!r.is_resident(B, &unrelated));
    assert!(blocks.iter().all(|b| !r.is_resident(B, b)));
    assert!(r.inject_copy(B, blocks.clone()).is_err());
    assert!(
        r.receive_after(A, unrelated.clone(), NonZeroU64::MIN)
            .is_err()
    );
    for b in blocks {
        assert_eq!(r.step().unwrap(), Some(Event::BlockReceived(B, b.clone())));
        assert_eq!(r.now_ns(), start + 125_000_000);
        assert!(r.is_resident(B, &b));
        assert!(!r.workers[B as usize].cache.is_incoming(&b));
    }
    assert_eq!(r.delivered_bytes(), 128 << 20);
    assert_eq!(r.injected_delivered_bytes(), r.delivered_bytes());
    assert_eq!(r.used_kv_tokens(B) * BYTES_PER_TOKEN, 128 << 20);
    assert!(r.waiters.is_empty());
    r.receive_after(A, unrelated, NonZeroU64::MIN).unwrap();
}
