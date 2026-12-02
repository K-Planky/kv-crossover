# Destination overlap: paired policy results

> **Summary (Paired policy comparison on designed A100 grid, not a trace-prevalence estimate):** **Verdict: not useful on this grid.** Because local reuse `A/12` remained faster than every interior B cut in all four B-only interior-win cells, longest-only and budgeted routing chose identical placements for all **90 of 90 paired measured arrivals** across **all 18 of 18 cells**. Neither menu ever selected a strict interior cut; focal TTFT, focal TPOT, goodput (81/90 on time, 1.800 req/s), physical drain traffic (6,912 MiB), and neighbor token gaps tied in every cell.

This report is step 2 of the four-part overlap study, evaluating closed-loop policy routing under the [frozen paired-policy protocol](overlap-v1.md#s35-paired-policy-verdict-regardless-of-s34s-winner) ([`overlap-v1.toml`](overlap-v1.toml)). In [the destination-overlap forced-cut study](overlap-forced-results.md), four partial-overlap cells showed a B interior cut beating both B endpoints by ≥20 ms, yet `A/12` remained faster in every one. Here, independent routing confirms that those B-only interior optima produce zero closed-loop gains. To test whether partial copying wins once Worker A carries real queue wait, see [the source-queue forced-cut study](overlap-source-forced-results.md) and [the source-queue paired-policy study](overlap-source-paired-results.md).

## Every cell

Both arms had the values below. `A/12` reuses all twelve blocks on A; `B/12` copies all twelve to B. Coverage is the number of positive B cuts whose own batch is usable by the zero-copy B busy marker, **not** the number of blocks delivered by that marker in the chosen run. Time columns are in ms. MiB counts all physical receipts through drain.

| B setup tokens | Link (GiB/s) | Coverage (of 12) | Probe cut | Predicted TTFT | Actual TTFT | Actual TPOT | On time (of 5) | Drain MiB | ID 3 gap p95 / max |
| ---: | ---: | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| 128 | 0.375 | none (0) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 10.897 / 27.595 |
| 128 | 0.5 | none (0) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 10.897 / 27.595 |
| 128 | 0.625 | none (0) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 10.897 / 27.595 |
| 128 | 0.875 | none (0) | B/12 | 955.559 | 952.026 | 14.702 | 5 | 768 | 11.364 / 29.994 |
| 128 | 1.25 | none (0) | B/12 | 698.154 | 693.532 | 11.720 | 5 | 768 | 11.364 / 29.929 |
| 128 | 12.5 | some (4) | B/12 | 154.358 | 155.006 | 11.229 | 5 | 768 | 11.364 / 29.932 |
| 1,536 | 0.375 | some (1) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 26.400 / 27.691 |
| 1,536 | 0.5 | some (2) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 26.400 / 27.691 |
| 1,536 | 0.625 | some (3) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 26.400 / 27.691 |
| 1,536 | 0.875 | some (4) | B/12 | 957.051 | 950.340 | 13.565 | 5 | 768 | 26.905 / 29.929 |
| 1,536 | 1.25 | some (6) | B/12 | 695.497 | 691.849 | 11.721 | 5 | 768 | 27.423 / 29.932 |
| 1,536 | 12.5 | all (12) | B/12 | 412.130 | 411.814 | 11.229 | 5 | 768 | 27.423 / 29.932 |
| 4,096 | 0.375 | some (5) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 27.964 / 28.617 |
| 4,096 | 0.5 | some (7) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 27.964 / 28.617 |
| 4,096 | 0.625 | some (8) | A/12 | 1216.468 | 1193.237 | 13.763 | 4 | 0 | 27.964 / 28.617 |
| 4,096 | 0.875 | all (12) | B/12 | 974.701 | 974.207 | 13.567 | 5 | 768 | 27.989 / 29.932 |
| 4,096 | 1.25 | all (12) | B/12 | 974.701 | 974.207 | 13.567 | 5 | 768 | 27.989 / 29.932 |
| 4,096 | 12.5 | all (12) | B/12 | 974.701 | 974.207 | 13.567 | 5 | 768 | 27.989 / 29.932 |

In each arm, the probe reused at A in nine cells and copied to B in nine. Those were the only transfers. The 72 continuation placements per arm were 54 local reuses and 18 recomputes. All nine misses were probes that reused at A and exceeded the 1,000 ms TTFT target; no measured arrival missed 100 ms TPOT. Every measured pair had both TTFT and TPOT, with zero paired delta. There were no rejections or decode-capacity failures. Each neighbor completed with 374 qualifying gaps. The underlying replay events were identical between arms in every cell, not just the aggregate counts.

## Slices and verdict

Cells are equally weighted: each contributes five offered requests and 2.5 measured seconds, with follow-through to completion. ID 3 is not in the cohort. No rows were dropped. Counts and bytes are pooled within each slice; these cells are scenarios, not independent deployments.

| Setup regime | Cells | Probe TTFT wins / ties / losses for budgeted | On time / offered (each arm) | Goodput (on-time/s, each arm) | Drain MiB (each arm) |
| :--- | ---: | :--- | ---: | ---: | ---: |
| none | 5 | 0 / 5 / 0 | 22 / 25 | 1.760 | 1,536 |
| **some** (primary) | **9** | **0 / 9 / 0** | **39 / 45** | **1.733** | **2,304** |
| all | 4 | 0 / 4 / 0 | 20 / 20 | 2.000 | 3,072 |
| Grid | 18 | 0 / 18 / 0 | 81 / 90 | 1.800 | 6,912 |

- **Choice and benefit failed.** No interior probe cut occurred in `some`. Mean focal TTFT saving there was **0 ms** (latency path needs ≥20 ms); mean physical saving was **0 MiB/cell** (byte path needs ≥64 MiB/cell). Mean focal TTFT regression was 0 ms (byte path ceiling 5 ms). Grid bytes did not increase. Neither benefit path passed.
- **All full-grid guards passed.** Every probe had a first token; focal regression was 0 ms in each cell (limit 20 ms). Every cell had zero on-time gains and losses by ID and no newly incomplete ID. Neighbor p95 and max gap regressions were 0 ms in each cell (limits 5 and 25 ms).
- **No serial fallback** occurred on any of the 90 routed arrivals per arm, including the continuation. Longest-only used 8,692 projected phases in total (max 409 per arrival); budgeted used 41,399 (max 2,003), both under the 4,096 per-arrival cap. This is scoring work, **not** decision CPU time, which the registration excluded. The menu-only verdict is **not useful on this grid**, not inconclusive.

## Why the forced result did not turn into policy gain

[The destination-overlap forced-cut study](overlap-forced-results.md) found four partial-overlap cells where an interior B cut beat both B endpoints by ≥20 ms. In **all four**, budgeted scoring also ranked that same interior cut best **on B**, but ranked `A/12` faster still. For example, with 1,536 setup tokens at 0.5 GiB/s, budgeted predicted **1,497.054 ms** for `B/3` versus **1,216.468 ms** for `A/12`. The destination-overlap forced-cut study measured **1,491.482 ms** when forced to `B/3` versus **1,193.237 ms** for `A/12`. Local reuse won both the prediction and the execution. None of the other cells had a globally fastest forced interior cut either. The wider menu exposed a real within-destination trade-off, but could not turn it into a faster global placement in these states.

The two closed-loop histories happened to stay identical here. That is an observed outcome, not an assumption about where scores would be evaluated if a placement changed later state. The experiment used a fixed synthetic feed, a profiled A100 model, and one equal-sharing link; it does not establish production gains or trace prevalence. Untouched-trace validation would require a separate decision and registration.

## Rebuild and inspect

From the repository root (pinned Rust toolchain, no trace inputs needed):

```sh
(
  set -eu
  out=target/overlap-v1/paired
  mkdir -p "$out"
  pending=$(mktemp "$out/.audit.XXXXXX")
  trap 'rm -f "$pending"' EXIT
  cargo run --release --locked --example check_overlap -- --paired > "$pending"
  mv -f "$pending" "$out/audit.json"
)
```

The command refuses drift in the [frozen registration](overlap-v1.toml), [protocol prose](overlap-v1.md), paper config, or A100 profile. It checks the setup witness and buffers the complete audit before writing to stdout; the shell publishes it by rename only on success. Reruns are byte-identical. This does not update `target/paper/`, `target/followup-v1/`, or the separate `target/overlap-v1/forced/` audit.

Each of the 36 replays starts empty, follows the registered setup placements, then independently routes IDs 6–10 with scheduler-aware compute and contention-aware link forecasts. Only the menu differs. The arms match at the probe before scoring; they do not share state after the probe. In the JSON, each cell includes the setup `witness`, two full runs (decision, ledger, and ordered event records), per-arrival forecast tables, and paired metrics. `measured` lists every cohort ID, its chosen cut, predicted and executed TTFT, executed TPOT, status, and on-time flag for each arm. Signed `*_change` values are budgeted minus longest-only; missing measurements are `null`. `first_placement_difference` covers the entire feed. The count and nearest-rank p95/max in `neighbor_gaps` use consecutive ID 3 token ticks with both endpoints at or after the probe, through drain. Each physical `BlockReceived` counts once; joined requests do not add copies.
