# Continuous 1× trace matrix: compute forecasts helped more than extra cuts

This is the registered [v1 trace matrix](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29), not the [reset replication](replication-results.md) or the [designed workload](designed-results.md). Each of eight policies replays each trace once from empty state at original speed and drains after the final arrival. All 16 runs use the same physical scheduler, cache, and 12.5 GiB/s link. We reran the four S18 continuous cells with the matrix instrumentation; their ledgers and physical totals match S18. The 26 fixed 60 s cohorts per trace contain 2,920 conversation and 8,238 tool/agent arrivals. The rest of the arrivals still affect state. The replay includes only the qualified A100 subset: for example, conversation retains just 14.95% of original reusable prefix tokens under the unlimited-history audit. These blocks are not independent deployments.

![Pooled high-minus-low goodput changes, holding the other two factors fixed. All points lie below +0.1 on-time requests/s.](trace-matrix-contrasts.svg)

## Goodput and physical work

Each numerator below counts completed requests meeting both applicable targets. The denominator is 1,560 measured seconds per trace. Aware and nominal link forecasts have **identical executed ledgers and receipt ticks** at all four fixed menu/compute settings on both traces, so they share a table row. This does not mean that their predictions or projection work were identical.

| Menu | Compute | Conversation on time | Tool/agent on time | Conversation receipt GiB (cohorts / whole) | Tool/agent receipt GiB (cohorts / whole) |
| --- | --- | ---: | ---: | ---: | ---: |
| Longest | Serial | 1,386 | 1,799 | 60.81 / 156.12 | 52.94 / 134.88 |
| Budgeted | Serial | 1,386 | 1,799 | 60.81 / 156.12 | 52.94 / 134.88 |
| Longest | Scheduler-aware | 1,462 | 1,870 | 61.56 / 135.44 | 63.19 / 136.81 |
| Budgeted | Scheduler-aware | 1,463 | 1,878 | 59.19 / 128.25 | 57.00 / 128.06 |

**Registered primary contrast: budgeted minus longest at scheduler-aware/aware.** Conversation gained 63 on-time IDs and lost 62, net **+0.00064 on-time requests/s**. Tool/agent gained 96 and lost 88, net **+0.00513/s**. The block deltas ranged from −0.100 to +0.067/s (8 negative, 9 zero, 9 positive) and from −0.133 to +0.183/s (6 negative, 13 zero, 7 positive), respectively. Only 3 / 2,920 and 1 / 8,238 decisions chose strict interior cuts, or 3 / 352 and 1 / 315 among eligible measured arrivals. Eligible means a feasible interior extension on at least one worker. Interior means beyond the resident prefix but shorter than the largest feasible extension on the *chosen* worker. All other menu/compute settings had zero strict interior selections, except the corresponding budgeted/scheduler-aware/nominal cells, which chose the same cuts.

The scheduler-aware-minus-serial effect was **+0.049 / +0.046/s** (conversation / tool/agent) at fixed longest, and **+0.049 / +0.051/s** at fixed budgeted, with either link forecast. At longest, 273 gains and 197 losses in conversation and 396 gains and 325 losses in tool/agent underlie those net changes. The only nonzero pooled two-factor interaction is menu × compute (+1 / +8 net on-time, for *each* fixed link forecast). Every interaction involving link, including the three-way interaction, is zero. None of the pooled effects reaches the predeclared **+0.1/s** scale (156 extra successes); this is a decision threshold, not a significance test. These are closed-loop policy contrasts: a changed cut can alter subsequent cache state, and the net differences do not identify the effect of one individual cut.

Among paired token recipients at fixed longest, scheduler-aware changes median TTFT by −5.2 / −66.7 ms; among pairs with at least two tokens in each run it changes median TPOT by +0.46 / +0.64 ms. At scheduler-aware/aware, switching to budgeted gives zero median paired shifts for both metrics on both traces, while reducing physical receipts in the measured intervals by 2.375 / 6.188 GiB. Bytes are counted once by **each block's receipt tick** in `[start, end)`, regardless of when its request arrived; the whole-stream total also includes off-window and post-arrival drain receipts. A request's target outcome instead belongs to its arrival cohort, even if it emits later.

Every measured conversation arrival completed. In tool/agent, the serial rows had 35 rejections and 19 decode capacity failures; scheduler-aware had 26 and 33 at longest, 29 and 22 at budgeted. None is credited on time. No first token: 35, 26 and 29 respectively. Only the budgeted/scheduler-aware cells used the phase-cap fallback: per link arm, 0 measured / 1 whole-stream in conversation and 2 measured / 7 whole-stream in tool/agent.

## Same-view, same-action calibration

At each serial/longest/nominal reference arrival, run the scheduler-aware scorer on the same immutable view with the same menu and link forecast. Compare both scores for **the reference placement that actually ran**, not the shadow winner. Neither scorer sees future arrivals or recorded output lengths. The result tests prediction of reference TTFT, not whether the scheduler-aware policy picked the fastest action.

| Trace | First token / absent | Median signed error, serial → scheduler (ms) | Median absolute error, serial → scheduler (ms) | p95 absolute error, serial → scheduler (ms) |
| --- | ---: | ---: | ---: | ---: |
| Conversation | 2,920 / 0 | +9,298.0 → −14.5 | 9,298.0 → 15.5 | 25,312.0 → 354.0 |
| Tool/agent | 8,203 / 35 | +14,469.5 → −123.3 | 14,469.5 → 126.2 | 56,275.7 → 441.3 |

Errors are predicted minus observed, including partial responses with a token and excluding absent TTFT. No measured reference shadow fell back. Scheduler-aware was much closer here but generally predicted too early; knowing the scheduler is not knowing future workload or output lengths.

## Rebuild and audit

From the repository root (pinned Rust toolchain, Python 3.11+ standard library):

```sh
mkdir -p target/followup-v1
cargo run --release --locked -- run-trace-matrix --config experiments/followup-v1.toml \
  > target/followup-v1/trace-matrix.json &&
python3 experiments/trace_matrix.py target/followup-v1/trace-matrix.json \
  target/followup-v1/trace-matrix
```

The output directory must not exist; move any prior result aside before regenerating. On an i5-12500H the built replay takes about 12 s and emits about 59 MiB of audit JSON; reporting takes about 2.5 s. Nothing writes into `target/paper/` or executes reset windows. The reporter independently checks source IDs, original ticks, cohort bounds and token counts and produces:

- `cells.csv`: all eight policy cells per trace/block and pooled, with targets, failures, interior cuts and their denominators, fallback, latency and receipt bytes.
- `pairs.csv`: all 12 single-factor contrasts per trace/block and pooled, with gained and lost IDs counted separately, net rates, threshold check, per-ID latency differences and missing-pair counts.
- `interactions.csv`: six two-factor conditional differences of differences and one three-factor difference, per trace/block and pooled. The order is high minus low for each named factor, with the remaining factor fixed where applicable. No averaging over factor levels.
- `calibration.csv`: both errors against one executed action, with absent-token and fallback counts. `runs.csv`: whole-stream arrivals, fallbacks and byte scope. `pooled-contrasts.svg`: the figure above.

Latency medians use the middle observation(s); p95 is nearest rank. For paired latency, take the difference for each shared ID *before* computing percentiles. One-token responses have no TPOT; partial responses contribute to TTFT/TPOT summaries if enough tokens were received and still count as failed for goodput. Empty latency samples are blank, not zero. The full audit retains each arrival's ledger and cut-menu evidence, per-block physical receipt ticks and the action-keyed reference calibration. These results concern two released trace streams under this replay model, not fleet-wide goodput or an online experiment.
