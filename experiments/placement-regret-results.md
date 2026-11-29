# Placement regret on six registered reset arrivals (S29)

**Simulated interventions on the qualified A100 subset, not an oracle router or
an estimate of fleet-wide regret.** At 1× in reset blocks 1, 11 and 21 of each
trace, replay with the original longest/serial/nominal policy. Select the first
measured arrival with at least two feasible worker/cut pairs, in source file
order within a timestamp. Rerun the same warm-up, force just one feasible
placement at that arrival, then resume the same nominal policy through the fixed
follow-up and drain. Later decisions can change. This sample comes from the
[frozen v1 registration](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29);
it is distinct from the [post-selected 1076 teaching case](inspect-1076.md) and
from the [continuous policy matrix](trace-matrix-results.md).

| Trace | Block | Qualified offered | Source line | Nominal worker | Forced A TTFT (ms) | Forced B TTFT (ms) | Nominal regret (ms) | Other measured on-time gains / losses (net) |
|---|---:|---:|---:|:---:|---:|---:|---:|---:|
| Conversation | 1 | 84 | 993 | B | 704.405 | **653.425** | 0 | 0 / 1 (−1) |
| Conversation | 11 | 119 | 4783 | A | 841.238 | **837.352** | 3.885 | 11 / 7 (+4) |
| Conversation | 21 | 118 | 9043 | B | 96.556 | **95.668** | 0 | 12 / 7 (+5) |
| Tool/agent | 1 | 249 | 1947 | B | 118.040 | **81.327** | 0 | 12 / 12 (0) |
| Tool/agent | 11 | 324 | 9535 | B | 6112.138 | **3518.199** | 0 | 11 / 18 (−7) |
| Tool/agent | 21 | 346 | 17864 | A | 3718.246 | **3631.365** | 86.881 | 13 / 23 (−10) |

The last column compares the **non-nominal** branch to the reference, excluding
the focal arrival. Times and differences are rounded separately. All six
blocks selected their first measured arrival (source times 330,000, 1,530,000,
and 2,730,000 ms). Each case had exactly two placements, both local waits:
A and B each had one resident block, except tool/agent 1947 where each had 12.
There were no remote cuts, empty blocks, first-token ties, or no-token branches.
The focal arrival's on-time status did not change: tool/agent blocks 11 and 21
missed the TTFT target on both workers; the other four focal arrivals met both
targets in both branches. All six forced nominal choices reproduced the full
reference ledgers and events.

**Predictions vs. outcomes.** All eight menu × compute × link combinations
ranked the workers in the same order within each case, with no fallback. The
scheduler-aware arm predicted the chosen action's TTFT more closely in four
cases and matched the serial forecast in two, but did not fix either ranking
error. In tool/agent block 21, B's first token was 86.881 ms faster but choosing
it cost ten net on-time responses among other measured arrivals. In conversation
block 21, the slower A branch gained five net. None of the 146 already-admitted
requests across these snapshots changed on-time status, including the active
warm-up arrivals outside the measured denominator. In five cases at least one
already-emitting neighbor's token series changed. Zero net or no threshold
crossings do not mean identical execution.

This sample probes ranking over legal placements on one state; it has no power
to show that selecting copy length or modeling independent traffic never helps.
The branches use the released trace's arrivals and recorded lengths for simulated
execution only. Neither future information nor observed branch results can affect
a forecast or subsequent policy choice.

## Rebuild and read the audit

From the root, run (outputs are separate from primary and other v1 runs):

```sh
mkdir -p target/followup-v1
cargo run --release --locked -- run-placement-regret --config experiments/followup-v1.toml \
  > target/followup-v1/placement-regret.pending.json &&
mv target/followup-v1/placement-regret.pending.json target/followup-v1/placement-regret.json
```

The runner checks the registered config and input digests, emits a versioned
JSON audit, and does not replace the published file on replay failure when used
as above. `samples` has one entry per registered trace/block, with half-open
source-time bounds and a scan through the first eligible arrival (or through the
whole measured interval if `case` is null). Candidate indices are zero-based and
identify the worker and total reusable prefix cut, including resident blocks.
`rankings` pairs each arm's predicted TTFT and block readiness with those same
indices in production tie-break order. Equal predicted times are still latency
ties, even though the production tie-break orders them. The longest menu is
scored independently; it is not a truncation after the budgeted projection cap.

A branch can have an observed TTFT even if it fails later; no token means null
TTFT, not zero or infinity. `first_tokens` gives all tied fastest candidate
indices, no-token indices and a separate all-failed-to-emit flag. Regret is the
branch's arrival-to-first-token duration minus the smallest such duration among
branches with a token, undefined (`null`) without both times. An empty case is
not an all-failed branch set. `forced_reference_matches` is null if there is no
accepted nominal placement to force.

Branch ledger times and physical receipts use the reset clock (integer ns);
add `bounds.reset_ms × 1,000,000` for source time. `measured_other_on_time`
compares the fixed measured cohort minus the focal request. `active_on_time`
compares everyone admitted and unfinished at the decision, including pending
copies, prefill and decode, whether or not measured. These cohorts can overlap;
do not add their deltas. The already-emitting subset's token series starts at
the last pre-decision token. Whole-run delivered bytes include warm-up and
later effects; a focal wait starts no transfer, even when later receipts change.
