# Decision card: What if request 1076 had waited on B?

**Post-selected tool/agent replay, not a production observation or a new policy
comparison.** Replay the original 1× window with nominal routing up to request
1076. Force just that arrival, then let nominal routing continue and drain.
The resulting state can change subsequent placements; these are total
simulated consequences under that continuation, not isolated copy timings.

```sh
mkdir -p target
cargo run --release --locked -- inspect --config experiments/paper.toml \
  --trace toolagent --window-start-ms 120000 --load 1 --policy nominal \
  --request-id 1076 > target/inspect-1076.json
```

## Pick from the same queue, cache and link state

Source time **179,999 ms** (replay **89,999 ms** from the 90 s warm-up origin).
Request 1076 has 7,173 prompt tokens. A has the first **12** full blocks
(6,144 tokens); B has **14** (7,168). Request 1061 has already started sending
two **different** blocks to B in the same tick. The link has 128 MiB outstanding
at this decision. All branches check the same pre-decision events, cache matches,
active transfers and scores. Forcing the nominal winner reproduces the entire
reference ledger and its events, not just 1076's TTFT.

| Force | Total prefix (blocks) | New copy (MiB) | Nominal forecast TTFT (ms) | Observed TTFT (ms) | Observed mean TPOT (ms) |
|---|---:|---:|---:|---:|---:|
| A: recompute the local suffix | 12 | 0 | 20,924.732 | 4,522.709 | 49.431 |
| A: copy one block (budgeted only) | 13 | 64 | 20,849.771 | 4,599.237 | 28.742 |
| A: copy both (nominal winner) | 14 | 128 | **20,773.988** | 4,466.450 | 28.591 |
| B: wait with the local prefix | 14 | 0 | 21,571.573 | **1,662.062** | 90.579 |

- **The ranking is wrong on this snapshot:** B is actually fastest among all
  four legal branches, by 2,804.388 ms versus the nominal winner. Every branch
  completes but misses the 1,000 ms first-token target and passes the 100 ms
  mean-TPOT target. No measured request changes on-time status: **133/325** in
  every branch, no gained or lost IDs.
- At the decision, nominal/aware predict +5/+10 ms readiness for A/13 and
  +10/+20 ms for A/14. The backlog estimate hides these differences, so the
  TTFT predictions match. Actual receipts: for A/13, A gets one block at +10 ms
  and B gets two at +15 ms. For A/14, both get two at +20 ms. With no new copy,
  B gets its two at +10 ms. None of these alternatives joins an active batch.
- **Already decoding, ID 935:** its last token before 1076 is at −40.126 ms;
  its next two are at +20.964 and +82.088 ms. The two gaps are 61.090 and
  61.123 ms. All 33 subsequent emissions of 935 have identical times across
  these branches. This does not assert the same for every neighbor.

## Read or rerun the branch file

`inspect` accepts either trace, a configured measurement-window start (source
ms), a configured load, one of `shortest`, `local`, `nominal`, `aware`, and a
qualified source line ID **inside** that half-open measurement window. Add
`--force-worker A --force-cut 13` to report only that alternative (the reference
control still runs). The cut is the total reusable prefix, including any
resident blocks. A missing/filtered/out-of-window ID or infeasible cut exits
nonzero without branch JSON. This command does not touch `target/paper/`.

The versioned JSON records the config SHA-256, source/replay bounds, the full
candidate table and both serial link forecasts, including legacy-menu membership.
Candidate indices are zero-based; the fastest list covers only evaluated branches
with a first token, includes ties and is empty if none produce a token. Target
success requires completion; even a partial failure can have a TTFT. Observed
timestamps and predicted durations are integer ns (not source times); subtract
`replay_arrival_ns` to align token times and receipts with the decision. Each
neighbor series starts with the last pre-decision token so the crossing gap is
visible. Receipts are physical blocks by destination/tick for the entire
post-decision stream, not attributed to just the focal request. `new_copy_bytes`
is the work started by the placement; joined batch remainders are dependencies,
not new bytes. Run delivered bytes include warm-up and drain. Gained/lost IDs
are paired against the reference, restricted to the measured arrival cohort.
