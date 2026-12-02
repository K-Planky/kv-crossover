# Designed A100 policy grid: regime map

> **Summary (Synthetic A100 designed policy grid, not a Mooncake trace result):** Across all **288 registered replays** (2,592 measured decisions), **budgeted and longest-only menus tied in all 144 fixed-compute/link pairs with zero strict interior cuts**. Neither scheduler-aware compute forecasting nor contention-aware link forecasting produced a positive goodput gain on this grid: holding the other factors fixed, scheduler-aware lost on-time successes in 30 of 144 ordering-specific pairs (114 ties) and contention-aware link forecasting lost one success in 18 of 144 pairs (126 ties).

All 288 registered replays under the [follow-up v1 registration](followup-v1.md#designed-workload-and-traffic-grid-s26s27) ([`followup-v1.toml`](followup-v1.toml)) ran from empty state through drain. A policy controlled every measured arrival (IDs 8–16, 5–8 s); only the setup placements were forced. Each cell has nine offered arrivals, and goodput divides the on-time count by **three seconds**, not by the observed drain time. TTFT ≤ 1,000 ms and TPOT ≤ 100 ms are both required. The three registered orderings (seeds 11, 23, and 47) permute the same family wave recipe; all reported paired ranges collapsed to single values. They are not three independent deployments or evidence of robustness to different arrival mixes.

![Designed policy atlas: probe cuts, observed goodput and latency differences, and routed bytes](figures/designed-atlas.svg)

## What changed

- **Copy budget (menu contrast):** All 144 fixed-compute/link budgeted-vs-longest pairs chose the same placements and had the same observed outcomes. The primary scheduler-aware/aware contrast also tied in every cell. There were **zero strict interior cuts in 2,592 measured decisions**; every arrival had an interior option in the expanded menu of its own view. The hand fixture proves that an interior optimum is possible, not that this grid finds one. To test partial copying where Worker B's busy phase actually overlaps transfer arrivals, see the follow-up [destination-overlap](overlap-forced-results.md) and [source-queue crossover](overlap-source-forced-results.md) studies.
- **Scheduler forecast (compute contrast):** Holding menu and link fixed, scheduler-aware lost two successes in 24 ordering-specific pairs and one in six; the other 114 had zero net change. For example, at 1 GiB/s without injection, the longest/aware probe still takes `B/12` but the scheduler arm loses two of nine deadline successes (−0.67/s). Its median paired TTFT delta is zero. There were no projection fallbacks among 1,296 scheduler-aware decisions.
- **Link forecast (link contrast):** Holding menu and compute fixed, aware lost one success in 18 ordering-specific pairs; the other 126 tied on net successes. At 2 GiB/s with independent traffic, longest/serial changes later placements without changing the on-time set: paired median TTFT improves by 10.771 ms, but the paired p95 worsens by 193.734 ms. The neighbor's p95 gap improves by 3.346 ms; routed bytes are unchanged. A quicker first token or reduced interference is not a goodput gain. The reported prediction errors are for each arm's own winners, not a same-action test of estimator accuracy.

Every measured response completed and passed TPOT. There were 522 TTFT misses across all 2,592 evaluations (repeated requests in different simulated arms); individual runs had five to nine deadline successes. No cell was excluded for load or poor outcomes. The grid does not establish how often these situations arise in the qualified traces, or what would happen with different traffic, KV capacity, service timings, or a different fabric.

## Two checks from the ledger and receipt clock

**Seed 11, 1 GiB/s, independent, longest/serial.** ID 8's nominal `B/12` copy and the independent setup each send 0.75 GiB. Started together at 5 s, they both finish at `5 + 2 × 0.75/1 = 6.5 s`. The aware arm selects cold B and only the injected copy crosses, finishing at 5.75 s. Aware improves the probe's observed TTFT from 1,593.699 to 1,448.271 ms (both miss). ID 13 instead goes from 823.803 to 1,044.044 ms (TPOT passes both times); it is the only lost ID. On-time IDs go from `11 12 13 14 15 16` to `11 12 14 15 16`, so paired goodput is `−1/3` on-time requests/s even though routed traffic drops 768 MiB. The neighbor's maximum gap shrinks, but its p95 gap grows from 12.454 to 28.838 ms.

**Seed 11, 12.5 GiB/s, longest/serial/aware.** For the probe's family, no-injection and joinable each show exactly twelve receipts at 5.060 s (`5 + 0.75/12.5`). In no-injection, ID 8 starts the copy and ID 9 joins; in joinable, both join the setup batch without sending a byte. Both replays deliver probe 8's first token at 5,150,443,056 ns. Check it from the timing table: B's in-progress neighbor step ends at 5,061,558,925 ns. The next three prefill chunks (two of 128 tokens and a 72-token tail charged at the 128 bucket) take `18,696,410 + 18,714,460 + 18,700,710` ns. Two intervening singleton decodes cost 10,770,595 ns each and the final two-request decode costs 11,231,361 ns. Their sum gives the ledger tick. With an independent injection and the same selected `B/12` action, the two probe-time batches finish at 5.120 s and ID 8's first token instead takes 215.067 ms from arrival (vs. 150.443 ms).

## Rebuild and audit

From the repository root with the pinned Rust toolchain and Python ≥ 3.11:

```sh
mkdir -p target/followup-v1
run=$(mktemp -d target/followup-v1/designed.XXXXXX)
cargo run --release --locked -- run-designed --config experiments/followup-v1.toml \
  > "$run/raw.pending.json" &&
mv "$run/raw.pending.json" "$run/raw.json" &&
python3 experiments/scripts/designed_atlas.py "$run/raw.json" "$run/report" &&
cmp "$run/report/atlas.svg" experiments/figures/designed-atlas.svg
```

`raw.json` contains the registration digest, observed first/last tokens and status per ID, neighbor token ticks, physical block receipts, and the selected predicted action/score plus candidate, phase, and fallback counts. The Python pass checks the full grid, offered IDs and times, output/target accounting, matched pre-injection state, cuts, and physical receipts vs. admission bytes. It reads audit data and never calls a policy. A replay error aborts the matrix with its cell in the error; a missing result is not treated as a tie. Neither command opens either trace or writes to `target/paper/`.

- `runs.csv`: all 288 runs, with chosen cuts in ID order (`B/12x` = transfer, `B/0l` = local cold; the number includes resident blocks), on-time IDs, target misses, incomplete counts, TTFT/TPOT, and predictor work counts.
- `pairs.csv`: all 432 one-factor ordering-specific comparisons. Deltas are right minus left at fixed settings for the other two factors. TTFT delta quantiles use paired IDs receiving a first token in both arms, with missing counts reported separately. P95 is nearest rank; for nine pairs it is the maximum. Gained/lost IDs compare deadline successes, not just totals.
- `ranges.csv`: min/max across orderings for each of the 144 matched settings and contrast configurations, plus the number of defined deltas.
- `atlas.svg`: three representative one-factor panels (checked in as [`figures/designed-atlas.svg`](figures/designed-atlas.svg)); the CSVs include all held-fixed settings. Neighbor gaps use consecutive output tokens of ID 7 whose later token is at/after the probe, through completion (including the gap straddling the probe). Physical MiB are run-wide through drain; setup and routed traffic are separate. Joining repeats no physical bytes.
