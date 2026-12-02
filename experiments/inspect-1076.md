# Decision Card: What If Request 1076 Had Waited on B?

> **Summary (Post-selected simulated counterfactual intervention, 1x Tool/agent A100 replay):**
> - **Not a production observation or a new policy comparison.** This audit replays the primary `1x` Tool/agent window (`120,000 ms` start) under nominal routing up to Request 1076, forces one legal placement at that single arrival, and resumes nominal routing through follow-up and drain.
> - **The serial ranking was wrong on this snapshot:** Waiting on Worker B (`B/14`) achieved **1,662.062 ms** observed TTFT, beating the nominal winner (`A/14`, **4,466.450 ms**) by **2,804.388 ms**.
> - **No cohort on-time count changed:** Every branch completes, misses the 1,000 ms TTFT target, passes the 100 ms mean-TPOT target, and leaves the measured cohort at **133/325** on time (zero gained, zero lost).

Because later placements under nominal continuation can diverge after the forced choice, these numbers are total simulated consequences under nominal continuation, not isolated copy timings. For the full policy comparison context, see [primary results](primary-results.md#request-1076-burst-two-copies-at-the-same-tick-no-routing-flip); for a registered non-cherry-picked sample across six reset blocks, see [placement regret results](placement-regret-results.md); for an interactive timeline walkthrough, see the [demo guide](../demo/README.md).

---

## Shared pre-decision state

- **Arrival tick:** Source time **179,999 ms** (replay **89,999 ms** relative to the 90 s warm-up origin).
- **Prompt and cache state:** Request 1076 has **7,173 prompt tokens**. Worker A holds the first **12** full blocks (6,144 tokens); Worker B holds **14** full blocks (7,168 tokens).
- **Active link traffic:** Request 1061 has already started sending two **different** blocks (**128 MiB**) to Worker B in the same tick, so **128 MiB** is outstanding on the link at this decision.
- **Verification:** All four branches check identical pre-decision events, cache matches, active transfers, and candidate scores. Forcing the nominal winner (`A/14`) reproduces the entire reference ledger and event stream, not only Request 1076's TTFT.

---

## Four forced branches

| Forced placement | Menu availability | Total prefix (blocks) | New copy (MiB) | Nominal forecast TTFT (ms) | Observed TTFT (ms) | Observed mean TPOT (ms) |
|---|---|---:|---:|---:|---:|---:|
| A: recompute local suffix (`A/12`) | Longest and budgeted | 12 | 0 | 20,924.732 | 4,522.709 | 49.431 |
| A: copy one block (`A/13`) | Budgeted only | 13 | 64 | 20,849.771 | 4,599.237 | 28.742 |
| A: copy both (`A/14`, nominal winner) | Longest and budgeted | 14 | 128 | **20,773.988** | 4,466.450 | 28.591 |
| B: wait with local prefix (`B/14`) | Longest and budgeted | 14 | 0 | 21,571.573 | **1,662.062** | 90.579 |

### Key observations

- **Ranking error vs. cohort impact:** Worker B (`B/14`) is fastest among all four legal branches by **2,804.388 ms** versus the nominal winner (`A/14`). Every branch completes, misses the 1,000 ms TTFT target, and passes the 100 ms mean-TPOT target. Across all 325 measured arrivals in the window, on-time status is unchanged: **133/325** in every branch, with zero gained or lost IDs.
- **Forecast readiness vs. observed receipts:** At the decision, nominal / aware link forecasts predict readiness at **+5 / +10 ms** for `A/13` and **+10 / +20 ms** for `A/14`. Worker A's ~20.7 s serial backlog estimate hides these millisecond differences, so nominal and aware TTFT predictions match. Actual physical receipts on the shared link:
  - `A/13`: A receives one block at **+10 ms**; B receives two blocks at **+15 ms**.
  - `A/14`: both A and B receive two blocks at **+20 ms**.
  - `A/12` or `B/14` (no new copy): B receives its two blocks at **+10 ms**.
  - None of the four alternatives joins Request 1061's active batch.
- **Already-decoding neighbor (ID 935):** Request 935 emits its last pre-decision token at **-40.126 ms**, followed by **+20.964 ms** and **+82.088 ms** (token gaps of **61.090 ms** and **61.123 ms**). All **33 subsequent emissions** of ID 935 occur at identical timestamps across all four branches. This does not imply that every other neighbor is unaffected.

---

## Reproduce and read the branch JSON

From the repository root (does not modify `target/paper/`):

```sh
mkdir -p target
cargo run --release --locked -- inspect --config experiments/paper.toml \
  --trace toolagent --window-start-ms 120000 --load 1 --policy nominal \
  --request-id 1076 > target/inspect-1076.pending.json &&
mv -f target/inspect-1076.pending.json target/inspect-1076.json
```

### CLI options and validation

`inspect` accepts either trace (`conversation` or `toolagent`), a configured measurement-window start in source ms, a configured load, one baseline policy (`shortest`, `local`, `nominal`, or `aware`), and a qualified source line ID **inside** that half-open measurement window.

- Pass `--force-worker A --force-cut 13` to evaluate only that single alternative (the reference control still runs).
- `--force-cut` specifies the **total reusable prefix** in complete blocks, including any resident blocks.
- Any missing, filtered, or out-of-window ID or infeasible cut exits nonzero without writing branch JSON.

### JSON schema notes

- Records the config SHA-256, source and replay window bounds, the full candidate table, and both serial link forecasts, including legacy longest-menu membership.
- Candidate indices are zero-based. The fastest list covers only evaluated branches that emit a first token, preserves ties, and is empty if no branch emits a token.
- Target success requires completion; a partial decode-capacity failure can still report an observed TTFT.
- Observed timestamps and predicted durations are integer nanoseconds on the replay clock (not source times); subtract `replay_arrival_ns` to align token times and block receipts with the decision tick.
- Each neighbor series begins at its last pre-decision token so the crossing token gap is visible.
- Receipts record physical block deliveries by destination and tick across the entire post-decision stream, not attributed solely to the focal request.
- `new_copy_bytes` counts new physical traffic started by the placement; joined batch remainders are logical dependencies, not new bytes. Run delivered bytes include warm-up and drain.
- Gained and lost IDs are paired against the reference run and restricted to the measured arrival cohort.
