# What does the routing decision cost on a laptop?

**The scheduler projection dominates measured scoring cost.** Across both
traces at fixed menu and link forecast, scheduler-aware scoring took roughly
10–11× the serial median and 14–19× the serial p95. At fixed scheduler-aware
compute and aware link, expanding the menu raised the p95 from 10.27 to 14.80 µs
(conversation) and from 16.80 to 18.63 µs (tool/agent), even though the median
changed little. Both comparisons use identical snapshots, not the states the
competing policies would create in separate replays.

This is a scoring microbenchmark, **not a production overhead or throughput
estimate**. [Separate simulated replays](trace-matrix-results.md) found scheduler
projection more accurate on the same executed action and somewhat better in
on-time goodput at fixed longest menu (+0.049/+0.046 requests/s), but neither gain
cleared the registered +0.1/s scale. Further widening the scheduler-aware/aware
menu saved simulated bytes but netted just 1 and 8 extra on-time requests in
the conversation and tool/agent cohorts, respectively. These results justify
studying the trade-off; they do not establish a deployment case for always
projecting or scoring every cut. No laptop timing was added to simulated service or goodput.

## Fixed snapshots and timing boundary

For each trace, replay the qualified A100 subset at 1× from time zero under the
**original nominal policy**. Capture the scorer's `RouterView` immediately
before placement at every arrival in the 26 [v1 continuous measurement
intervals](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29).
Keep intervening arrivals in the replay; this is not 26 resets. The fixed tapes
contain 2,920 conversation and 8,238 tool/agent views, including all 35
no-candidate tool/agent views. The four original implementations and all eight
matrix variants score exactly those same respective views. Timed winners are
never applied to the replay, and the view contains no recorded output length.

One untimed scoring pass per arm sets the reference. Seven timed passes record
one `Instant` elapsed sample per view and arm, rotating which arm goes first
across views and passes. The timed region includes scoring the offered plans,
allocations within scoring, selecting the winner and an optimization barrier
on the result; timer overhead is not subtracted. It excludes constructing the
view (including finding feasible prefix plans), cloning, trace/profile parsing,
replay and placement, dropping the returned score table, checking results, and
reporting. Every timed result must match the full untimed score table and winner
for that view and arm or the command fails. This single-threaded, repeated-view
measurement is sensitive to caching, allocator, scheduling and clock noise;
small differences, particularly between link forecasts, are not conclusions.

## Results

Intel Core i5-12500H laptop, x86-64 WSL2 Linux 6.18.33.2, Rust 1.99.0 locked
release build, process pinned to logical CPU 4 (`taskset -c 4`). The table is the
first of three complete invocations (4.3–4.9 seconds built, including replay and
JSON output, about 25 MiB JSON each). Budgeted/scheduler-aware/aware p95 was
14.408–14.796 and 18.485–18.633 µs across the three invocations, respectively.
The view keys, winners, candidate counts, phase counts and fallback flags
were identical.

Time is **median / p95 µs**, pooled over all seven samples per view (20,440 and
57,666 calls per arm). Candidates and phases are **mean / p95 / max per view**;
candidates count the returned score table, and phases are attempted scheduler
phases, including work discarded on fallback. The median averages the two
middle samples when necessary; p95 uses nearest rank. Fallback counts are per
view, not per repeated call.

### Conversation (2,920 views)

| Policy (menu / compute / link for matrix arms) | Scoring (µs) | Candidates | Phases | Fallbacks |
| --- | ---: | ---: | ---: | ---: |
| Primary shortest | 0.298 / 0.568 | 2.00 / 2 / 2 | 0 / 0 / 0 | 0 |
| Primary local | 0.247 / 0.536 | 2.00 / 2 / 2 | 0 / 0 / 0 | 0 |
| Primary nominal | 0.265 / 0.532 | 2.17 / 3 / 3 | 0 / 0 / 0 | 0 |
| Primary aware | 0.246 / 0.520 | 2.17 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / serial / nominal | 0.274 / 0.554 | 2.17 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / serial / aware | 0.258 / 0.542 | 2.17 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / scheduler-aware / nominal | 3.029 / 10.478 | 2.17 / 3 / 3 | 190.3 / 432 / 948 | 0 |
| Longest / scheduler-aware / aware | 2.853 / 10.268 | 2.17 / 3 / 3 | 190.3 / 432 / 948 | 0 |
| Budgeted / serial / nominal | 0.316 / 0.962 | 2.73 / 8 / 16 | 0 / 0 / 0 | 0 |
| Budgeted / serial / aware | 0.279 / 0.804 | 2.73 / 8 / 16 | 0 / 0 / 0 | 0 |
| Budgeted / scheduler-aware / nominal | 3.100 / 14.949 | 2.73 / 8 / 16 | 247.3 / 699 / 3,772 | 0 |
| Budgeted / scheduler-aware / aware | 3.038 / 14.796 | 2.73 / 8 / 16 | 247.3 / 699 / 3,772 | 0 |

### Tool/agent (8,238 views)

| Policy (menu / compute / link for matrix arms) | Scoring (µs) | Candidates | Phases | Fallbacks |
| --- | ---: | ---: | ---: | ---: |
| Primary shortest | 0.540 / 1.206 | 1.97 / 2 / 2 | 0 / 0 / 0 | 0 |
| Primary local | 0.485 / 1.139 | 1.97 / 2 / 2 | 0 / 0 / 0 | 0 |
| Primary nominal | 0.490 / 1.137 | 2.02 / 3 / 3 | 0 / 0 / 0 | 0 |
| Primary aware | 0.469 / 1.110 | 2.02 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / serial / nominal | 0.500 / 1.154 | 2.02 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / serial / aware | 0.484 / 1.130 | 2.02 / 3 / 3 | 0 / 0 / 0 | 0 |
| Longest / scheduler-aware / nominal | 5.474 / 17.048 | 2.02 / 3 / 3 | 243.5 / 566 / 1,687 | 0 |
| Longest / scheduler-aware / aware | 5.306 / 16.804 | 2.02 / 3 / 3 | 243.5 / 566 / 1,687 | 0 |
| Budgeted / serial / nominal | 0.560 / 1.330 | 2.20 / 3 / 16 | 0 / 0 / 0 | 0 |
| Budgeted / serial / aware | 0.516 / 1.214 | 2.20 / 3 / 16 | 0 / 0 / 0 | 0 |
| Budgeted / scheduler-aware / nominal | 5.445 / 18.603 | 2.20 / 3 / 16 | 269.1 / 632 / 4,096 | 2 |
| Budgeted / scheduler-aware / aware | 5.375 / 18.633 | 2.20 / 3 / 16 | 269.1 / 632 / 4,096 | 2 |

The two budgeted scheduler arms fell back at the same tool/agent IDs (13165
and 17279): 2/8,238 or 0.024% per arm. All other fallback fractions are zero.
This is on the **nominal reference state** only; it need not match fallback
rates on a different history or workload. The 4,096-phase cap bounds projected
phases, not elapsed microseconds or time outside scoring.

## Reproduce

From the project root (use a separate output from `target/paper`):

```sh
cargo build --release --locked
mkdir -p target/scoring
# Add `taskset -c 4` before the binary to match the affinity on the tested host.
target/release/kv-crossover bench-scoring --config experiments/followup-v1.toml \
  > target/scoring/timing.json.pending &&
  mv target/scoring/timing.json.pending target/scoring/timing.json
```

The command checks the unchanged v1 registration, baseline config, both traces
and timing table. The JSON carries aligned `(source line ID, replay tick in ns)`
keys, seven raw elapsed times in ns, winners (null when no candidate), work and
fallback per view, and summaries by trace and policy. Compare the non-timing
fields between invocations, not the JSON byte-for-byte. With `jq`, read just
the summaries with:

```sh
jq '.traces[] | {trace, views: (.view_keys | length), policies: [.policies[] | {policy, summary}]}' \
  target/scoring/timing.json
```
