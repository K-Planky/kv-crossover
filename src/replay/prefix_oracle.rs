//! Four-block hand fixture: force the cut, then measure physical replay events.
use super::*;
use WorkerId::{A, B};

pub const SHARED_BLOCKS: usize = 4;
const SHARED_TOKENS: usize = SHARED_BLOCKS * BLOCK_TOKENS;
const A_CONTEXT: usize = BLOCK_TOKENS;
const B_CONTEXT: usize = 3 * BLOCK_TOKENS;
const A_BUSY: RequestId = RequestId(1);
const B_BUSY: RequestId = RequestId(2);
const PROBE: RequestId = RequestId(3);
// Exact integer rate: 64 MiB every 20 ms.
const RATE: u64 = (64 << 20) * 50;

#[derive(Debug)]
pub struct MeasuredCut {
    pub ttft_ns: u64,
    pub delivered_bytes: u128,
}

/// Run one forced cut on B from fresh state (zero means recompute).
pub fn measure(cut: usize) -> Result<MeasuredCut, String> {
    let profile = fixture_profile();
    let mut replay = at_probe(&profile)?;
    let arrival_ns = replay.now_ns();
    place_probe(&mut replay, cut)?;
    while let Some(event) = replay.step()? {
        if let Event::WorkDone(B, Phase::Decode(ids)) = event
            && ids.contains(&PROBE)
        {
            return Ok(MeasuredCut {
                ttft_ns: replay.now_ns() - arrival_ns,
                delivered_bytes: replay.delivered_bytes(),
            });
        }
    }
    Err(format!(
        "four-block fixture cut {cut}: drained without a first token"
    ))
}

fn fixture_profile() -> Profile {
    Profile::prefix_oracle(SHARED_TOKENS, A_CONTEXT, B_CONTEXT)
}

fn at_probe(profile: &Profile) -> Result<Replay<'_>, String> {
    let row = |id: RequestId, arrival_ms, input_length: usize| Arrival {
        id,
        request: TraceRequest {
            arrival_ms,
            input_length,
            output_length: 1,
            hash_ids: vec![id.0 as u64; input_length.div_ceil(BLOCK_TOKENS)],
        },
    };
    let arrivals = vec![
        row(A_BUSY, 1, A_CONTEXT),
        row(B_BUSY, 1, B_CONTEXT),
        row(PROBE, 2, SHARED_TOKENS + profile::CHUNK),
    ];
    // A owns its background prompt and the probe prefix; B owns only
    // its own background prompt. Initial residency isn't link traffic.
    let warm = arrivals
        .iter()
        .zip([A, B, A])
        .map(|(row, worker)| (worker, BlockId::prompt(&row.request)))
        .collect::<Vec<_>>();
    let mut replay = Replay::new(arrivals, NonZeroU64::new(RATE).unwrap(), profile, 48 << 30)?;
    for (worker, blocks) in warm {
        for block in blocks {
            replay.receive_after(worker, block, NonZeroU64::MIN)?;
        }
    }
    while let Some(event) = replay.step()? {
        match event {
            Event::Arrival(A_BUSY) => replay.enqueue(A, A_BUSY)?,
            Event::Arrival(B_BUSY) => replay.enqueue(B, B_BUSY)?,
            // The workers dispatched at 1 ms, before this arrival at 2 ms.
            Event::Arrival(PROBE) => return Ok(replay),
            _ => (),
        }
    }
    Err("four-block fixture drained before probe arrival".into())
}

fn place_probe(replay: &mut Replay<'_>, cut: usize) -> Result<(), String> {
    let action = if cut == 0 {
        Action::Recompute
    } else {
        Action::Transfer { prefix_blocks: cut }
    };
    replay
        .place(B, PROBE, action)
        .map_err(|e| format!("four-block fixture cut {cut}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn forced_cuts_match_hand_oracle() {
        for (cut, expected_ms) in [90, 80, 70, 80, 90].into_iter().enumerate() {
            let result = measure(cut).unwrap();
            assert_eq!(result.ttft_ns, expected_ms * MS, "cut {cut}");
            assert_eq!(result.delivered_bytes, (cut as u128 * 64) << 20);
        }
    }

    #[test]
    fn tied_receipt_is_ready_before_dispatch() {
        let profile = fixture_profile();
        let mut replay = at_probe(&profile).unwrap();
        let blocks = BlockId::prompt(replay.request(PROBE).unwrap());
        assert_eq!(replay.now_ns(), 2 * MS);
        assert!(blocks.iter().all(|b| replay.is_resident(A, b)));
        assert!(blocks.iter().all(|b| !replay.is_resident(B, b)));
        place_probe(&mut replay, 2).unwrap();

        assert_eq!(
            replay.step().unwrap(),
            Some(Event::WorkDone(B, Phase::Decode(vec![B_BUSY])))
        );
        assert_eq!(replay.now_ns(), 42 * MS);
        let (dispatch_at, dispatch_seq) = replay
            .events
            .iter()
            .find_map(|Reverse((at, _, seq, tick))| {
                matches!(tick, Tick::Dispatch(B)).then_some((*at, *seq))
            })
            .unwrap();
        assert_eq!(dispatch_at, 42 * MS);
        for block in &blocks[..2] {
            assert_eq!(
                replay.step().unwrap(),
                Some(Event::BlockReceived(B, block.clone()))
            );
            assert_eq!(replay.now_ns(), 42 * MS);
        }

        // After the final receipt the probe is ready, and the dispatch
        // scheduled by the busy phase's completion hasn't run yet.
        let job = replay.workers[B as usize].prompts.front().unwrap();
        assert_eq!((job.id, job.processed), (PROBE, 1024));
        assert!(matches!(
            replay.events.peek(),
            Some(Reverse((at, _, seq, Tick::Dispatch(B)))) if (*at, *seq) == (dispatch_at, dispatch_seq)
        ));
        assert_eq!(
            replay.step().unwrap(),
            Some(Event::WorkDone(
                B,
                Phase::Prefill {
                    id: PROBE,
                    new_tokens: 128
                }
            ))
        );
        assert_eq!(replay.now_ns(), 44_500_000);

        // A's real busy phase persists past even the slowest B branch.
        loop {
            if let Event::WorkDone(A, Phase::Decode(ids)) =
                replay.step().unwrap().expect("A's decode completion")
            {
                assert_eq!(ids, [A_BUSY]);
                assert_eq!(replay.now_ns(), 121 * MS);
                break;
            }
        }
    }

    #[test]
    fn invalid_cut_is_refused_without_consuming_arrival() {
        assert!(
            measure(5)
                .unwrap_err()
                .contains("unsupported transfer prefix")
        );
        let profile = fixture_profile();
        let mut replay = at_probe(&profile).unwrap();
        let before = [A, B].map(|w| replay.used_kv_tokens(w));
        assert!(place_probe(&mut replay, 5).is_err());
        assert_eq!([A, B].map(|w| replay.used_kv_tokens(w)), before);
        assert!(replay.link.next_finish().unwrap().is_none());
        place_probe(&mut replay, 0).unwrap();
    }
}
