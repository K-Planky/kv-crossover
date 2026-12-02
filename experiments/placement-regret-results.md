# Placement Regret on Six Registered Reset Arrivals

> **Summary (Registered simulated counterfactual interventions on the qualified A100 subset, 1x reset blocks 1, 11, and 21):**
> - **Evidence scope:** Same-history forced placement branches under nominal continuation, **not** an oracle router, a new policy sweep, or an estimate of fleet-wide regret.
> - **Key result:** All six registered arrivals offered exactly two feasible placements (both local waits, no remote cuts), and all eight policy variants (`menu x compute x link`) ranked the two workers identically within every case with zero fallbacks. Nominal picked the faster worker in four of six cases (`0 ms` regret) and incurred **3.885 ms** (Conversation block 11) and **86.881 ms** (Tool/agent block 21) of first-token regret in the other two.
> - **Faster focal TTFT did not predict better cohort goodput:** Choosing the faster worker in Tool/agent block 21 cost **10 net on-time responses** among other measured arrivals (`13` gains / `23` losses), whereas choosing the slower worker in Conversation block 21 gained **5 net** (`12` gains / `7` losses).

This sample follows the selection rule frozen in the [continuous trace matrix and interventions registration](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29). It is distinct from the [post-selected Request 1076 teaching case](inspect-1076.md) and from the [continuous trace policy matrix](trace-matrix-results.md).

---

## Six registered reset cases

At `1x` speed in reset blocks 1, 11, and 21 of each trace, replay executes under the original longest / serial / nominal policy and selects the first measured arrival with at least two feasible `(worker, cut)` pairs, in source file order within a timestamp. Each branch replays the same warm-up, forces just one feasible placement at that focal arrival, and resumes nominal routing through the fixed follow-up and drain. Because later placements can change, each row measures full simulated consequences under nominal continuation.

| Trace | Block | Qualified offered | Source line | Nominal worker | Forced A TTFT (ms) | Forced B TTFT (ms) | Nominal regret (ms) | Other measured on-time gains / losses (net) |
|---|---:|---:|---:|:---:|---:|---:|---:|---:|
| Conversation | 1 | 84 | 993 | B | 704.405 | **653.425** | 0 | 0 / 1 (-1) |
| Conversation | 11 | 119 | 4783 | A | 841.238 | **837.352** | 3.885 | 11 / 7 (+4) |
| Conversation | 21 | 118 | 9043 | B | 96.556 | **95.668** | 0 | 12 / 7 (+5) |
| Tool/agent | 1 | 249 | 1947 | B | 118.040 | **81.327** | 0 | 12 / 12 (0) |
| Tool/agent | 11 | 324 | 9535 | B | 6112.138 | **3518.199** | 0 | 11 / 18 (-7) |
| Tool/agent | 21 | 346 | 17864 | A | 3718.246 | **3631.365** | 86.881 | 13 / 23 (-10) |

The final column compares the **non-nominal** branch against the nominal reference, excluding the focal arrival. Times and regret differences are rounded separately.

- **Selected arrivals:** All six blocks selected their very first measured arrival (source timestamps `330,000`, `1,530,000`, and `2,730,000 ms`).
- **Feasible menus:** Every case had exactly two placements, both local waits. Workers A and B each held 1 resident block, except Tool/agent line `1947` where each held 12 resident blocks. No remote cuts, empty blocks, first-token ties, or no-token branches occurred.
- **Focal target outcomes:** No focal arrival changed on-time status. Tool/agent blocks 11 and 21 missed the 1,000 ms TTFT target on both workers; the other four focal arrivals met both targets on both workers.
- **Reference verification:** All six forced nominal branches reproduced the entire reference ledger and event stream identically.

---

## Predictions vs. outcomes

- **Ranking agreement:** All eight `menu x compute x link` combinations ranked the workers in the same order within every case, with zero fallbacks. Scheduler-aware projection predicted the chosen action's TTFT more accurately in four cases and matched the serial forecast in two, yet did not correct either ranking error.
- **Downstream cohort trade-offs:** In Tool/agent block 21, Worker B emitted the focal first token **86.881 ms** faster, but routing there cost **10 net** on-time responses among other measured arrivals. Conversely, in Conversation block 21, forcing the slower Worker A branch gained **5 net** on-time responses.
- **Already-admitted neighbors:** None of the **146** already-admitted requests across these six snapshots changed on-time status, including active warm-up arrivals outside the measured cohort denominator. In five of the six cases, however, at least one already-emitting neighbor's token timestamps shifted: a zero net goodput delta or zero threshold crossings does not imply identical execution.
- **Causal scope:** This six-arrival sample probes single-state placement ranking; it has no statistical power to show that selecting partial copy lengths or modeling independent link traffic never helps. Simulated execution uses the released trace's arrivals and recorded output lengths, while neither future information nor observed branch outcomes ever enter a router forecast or subsequent policy choice.

---

## Rebuild and read the audit

From the repository root (writes to `target/followup-v1/`, separate from `target/paper/` and other v1 runs):

```sh
mkdir -p target/followup-v1
cargo run --release --locked -- run-placement-regret --config experiments/followup-v1.toml \
  > target/followup-v1/placement-regret.pending.json &&
mv target/followup-v1/placement-regret.pending.json target/followup-v1/placement-regret.json
```

The command verifies the registered config and input digests, emits a versioned JSON audit, and leaves any prior published JSON untouched on replay failure when staged through `.pending.json`.

### JSON schema notes

- `samples`: One entry per registered trace and block, recording half-open source-time bounds and the scan through the first eligible arrival (or through the whole measured interval if `case` is `null`).
- Candidate indices are zero-based and identify `(worker, total reusable prefix cut)`, including resident blocks.
- `rankings`: Pairs each policy arm's predicted TTFT and block readiness with candidate indices in production tie-break order. Equal predicted times remain latency ties even though the tie-breaker orders them. The longest menu is scored independently rather than truncated after the budgeted projection cap.
- A branch can record an observed TTFT even if it fails later during decode; no emitted token produces `null` TTFT, never zero or infinity. `first_tokens` reports all tied fastest candidate indices, no-token indices, and a separate all-failed-to-emit flag.
- Regret is `chosen arrival-to-first-token duration minus smallest such duration among branches with a token`, or `null` when either duration is undefined. An empty case is not an all-failed branch set. `forced_reference_matches` is `null` if no accepted nominal placement exists to force.
- Branch ledger timestamps and physical receipts use the reset clock (integer nanoseconds); add `bounds.reset_ms x 1,000,000` to obtain source time.
- `measured_other_on_time` compares the fixed measured cohort excluding the focal arrival. `active_on_time` compares every request admitted and unfinished at the decision (pending copies, prefill, and decode), whether measured or from warm-up. Because these cohorts can overlap, do not add their deltas.
- The already-emitting neighbor series begins at each neighbor's last pre-decision token. Whole-run delivered bytes include warm-up and downstream effects; a focal wait starts zero transfer bytes even when later receipts change.
