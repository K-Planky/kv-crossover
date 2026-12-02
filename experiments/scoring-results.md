# What Does the Routing Decision Cost on a Laptop?

> **Summary (Single-threaded laptop wall-clock CPU microbenchmark on fixed arrival snapshots):**
> - **Evidence scope:** Wall-clock CPU timing of all 12 router scorers (4 original + 8 matrix variants) on fixed `RouterView` tapes (`2,920` Conversation and `8,238` Tool/agent snapshots). This is **not** a production overhead or throughput estimate, and **no laptop timing was added to simulated service or goodput**.
> - **Key result:** **Scheduler projection dominates measured scoring cost.** Across both traces at fixed menu and link forecast, scheduler-aware scoring took roughly **10-11x** the serial median and **14-19x** the serial p95.
> - **Menu widening tail cost:** At fixed scheduler-aware compute and aware link, widening the menu from longest to budgeted raised p95 from **10.27 to 14.80 µs** (Conversation) and **16.80 to 18.63 µs** (Tool/agent), while changing the median little.

In [separate simulated replays](trace-matrix-results.md), scheduler-aware projection improved same-action TTFT accuracy and lifted goodput at fixed longest menu (`+0.049 / +0.046 requests/s`), though neither gain reached the registered `+0.1/s` scale. Widening the scheduler-aware / aware menu saved simulated physical bytes but netted only `1` and `8` extra on-time requests in the Conversation and Tool/agent cohorts, respectively. Together, these results motivate studying the accuracy-vs-overhead trade-off; they do not establish a deployment case for always projecting or scoring every cut.

---

## Fixed snapshots and timing boundary

For each trace, the benchmark replays the qualified A100 subset at `1x` speed from time zero under the **original nominal policy** and captures the scorer's `RouterView` immediately before placement at every arrival in the 26 [continuous measurement intervals](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29). Intervening arrivals stay in the replay (this is continuous history, not 26 resets).

- **Fixed tapes:** **2,920** Conversation views and **8,238** Tool/agent views, including all **35** no-candidate Tool/agent views. All four original scorers and all eight matrix variants evaluate those exact same snapshots. Timed winners are never fed back into replay, and `RouterView` contains no recorded output length.
- **Measurement protocol:** One untimed scoring pass per arm establishes the exact reference. Seven timed passes then record one `Instant` elapsed sample per view and arm, rotating which arm runs first across views and passes.
- **Included inside the timed boundary:** Scoring the offered plans, heap allocations inside scoring, selecting the winner, and an optimization barrier on the result. Timer overhead is not subtracted.
- **Excluded from the timed boundary:** Constructing `RouterView` (including finding feasible prefix plans), cloning, trace/profile parsing, replay execution and placement, dropping the returned score table, result verification, and JSON reporting.
- **Verification and noise caveats:** Every timed call must match the full untimed score table and winner for that view and arm, or the command exits with an error. Because single-threaded repeated-view timing is sensitive to CPU caching, allocator state, OS scheduling, and clock noise, small sub-microsecond differences (particularly between link forecasts) are not conclusions.

---

## Results

- **Host and build:** Intel Core i5-12500H laptop, x86-64 WSL2 Linux 6.18.33.2, Rust 1.99.0 locked release build, process pinned to logical CPU 4 (`taskset -c 4`).
- **Repeatability:** The tables below report the **first of three complete invocations** (**4.3-4.9 seconds** wall time once built, including replay and ~25 MiB JSON output each). Across all three invocations, budgeted / scheduler-aware / aware p95 ranged across **14.408-14.796 µs** (Conversation) and **18.485-18.633 µs** (Tool/agent), while all view keys, winners, candidate counts, phase counts, and fallback flags were identical.
- **Column definitions:** Scoring time is **median / p95 µs**, pooled over all seven samples per view (**20,440** Conversation calls and **57,666** Tool/agent calls per arm). Median averages the two middle samples when even; p95 uses nearest rank. Candidates and phases are **mean / p95 / max per view**: candidates count the returned score table, and phases count attempted scheduler phases including work discarded on fallback. Fallbacks are counted **per view**, not per repeated call.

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

The two budgeted scheduler-aware arms fell back to serial at the exact same Tool/agent IDs (**13165** and **17279**): **2 / 8,238** or **0.024%** per arm. All other fallback fractions are zero. This rate reflects the **nominal reference state** only and need not match fallback rates on a different history or workload. The 4,096-phase budget bounds projected scheduler phases, not elapsed microseconds or work outside the timed scoring call.

---

## Reproduce and inspect

From the project root (output path stays separate from `target/paper/`):

```sh
cargo build --release --locked
mkdir -p target/scoring
# Add `taskset -c 4` before the binary to match the affinity on the tested host.
target/release/kv-crossover bench-scoring --config experiments/followup-v1.toml \
  > target/scoring/timing.json.pending &&
  mv target/scoring/timing.json.pending target/scoring/timing.json
```

`bench-scoring` verifies the unchanged v1 registration, baseline config, both Mooncake traces, and A100 timing table. The JSON output records aligned `(source line ID, replay tick in ns)` keys, seven raw elapsed times in nanoseconds per view/arm, winners (`null` when no candidate is feasible), candidate and phase counts, fallback flags, and per-trace / per-policy summaries. Compare the non-timing fields across invocations rather than diffing the JSON byte-for-byte.

Inspect the per-policy summaries with `jq`:

```sh
jq '.traces[] | {trace, views: (.view_keys | length), policies: [.policies[] | {policy, summary}]}' \
  target/scoring/timing.json
```
