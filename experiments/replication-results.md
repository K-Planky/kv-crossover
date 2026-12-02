# Held-Out Later-Window Replication at 1x

> **Summary (Paired trace replay on the qualified A100 subset, 26 held-out 60 s cohorts per trace):**
> - **Policies compared:** The original **serial, longest-prefix** routers (nominal vs. contention-aware link forecasts) across 104 reset runs and 4 continuous runs (`1,560` measured seconds per series).
> - **Key result (zero placement divergence):** Aware and nominal produced **identical placements, actions, and transfer cuts** on every arrival in all 104 paired blocks (`0` losses, `104` ties, `0` wins; all block deltas `0.000 on-time requests/s`), well below the registered **+0.1 on-time requests/s** useful-gain scale (`156` net extra successes).
> - **Why they tied:** Under continuous replay, independent link overlap occurred on **3.36%** of Conversation arrivals (`98/2,920`) and **1.06%** of Tool/agent arrivals (`87/8,238`), yet **zero** arrivals had a changed TTFT prediction after `max(compute backlog, blocks ready)` and **zero** flipped their winner.

This replication was registered before inspecting the held-out windows in [follow-up protocol v1](followup-v1.md#replication-and-source-time-boundaries-s18) (commit `3a35ede`). It is separate from the [primary load sweep](primary-results.md), the [designed contention atlas](designed-results.md), and the [expanded continuous trace matrix](trace-matrix-results.md). Both policies observe fresh state and execute on the same physical simulator. Targets remain `TTFT <= 1,000 ms` and `TPOT <= 100 ms` (when applicable); incomplete responses count as misses.

---

## Paired goodput: zero placement divergence

| Trace | History | Offered | Nominal / aware on time | Nominal / aware on-time requests/s | Aware gained / lost |
|---|---|---:|---:|---:|---:|
| Conversation | Reset | 2,920 | 1,160 / 1,160 | 0.7436 / 0.7436 | 0 / 0 |
| Conversation | Continuous | 2,920 | 1,386 / 1,386 | 0.8885 / 0.8885 | 0 / 0 |
| Tool/agent | Reset | 8,238 | 1,699 / 1,699 | 1.0891 / 1.0891 | 0 / 0 |
| Tool/agent | Continuous | 8,238 | 1,799 / 1,799 | 1.1532 / 1.1532 | 0 / 0 |

Each row aggregates 26 matched 60 s measurement intervals (`1,560 s`). No paired execution differed in worker, action, or transfer cut anywhere in the stream, including warm-ups, intervening arrivals, and the continuous tail. All 104 policy-paired block contrasts were zero (`0` losses, `104` ties, `0` wins; minimum and maximum both `0`). No within-protocol pooled delta reached `+0.1 on-time requests/s` (`156` net extra successes). These are paired deterministic simulations on two released trace files, not independent block-level trials or a test of statistical significance.

![All 104 paired block deltas at zero across Conversation and Tool/agent under Reset and Continuous histories](figures/replication-deltas.svg)

---

## Contention funnel: observable overlap, zero exposed scores

Every count below comes from scoring **both** link forecasts on each nominal arrival snapshot without executing the shadow aware proposal. The denominator is **all measured qualified arrivals** in that row (`2,920` or `8,238`), not only the arrivals that transferred.

| Trace | History | Offered | Feasible remote plan | Independent overlap | TTFT exposed | Winner changed |
|---|---|---:|---:|---:|---:|---:|
| Conversation | Reset | 2,920 | 186 (6.37%) | 25 (0.86%) | 0 | 0 |
| Conversation | Continuous | 2,920 | 493 (16.88%) | 98 (3.36%) | 0 | 0 |
| Tool/agent | Reset | 8,238 | 206 (2.50%) | 20 (0.24%) | 0 | 0 |
| Tool/agent | Continuous | 8,238 | 451 (5.47%) | 87 (1.06%) | 0 | 0 |

![Continuous trace contention funnel and same-action TTFT calibration error on the qualified A100 subset](figures/trace-funnel-calibration.svg)

*Panel A plots the continuous contention funnel from the table above. Panel B contrasts serial vs. scheduler-aware same-action TTFT calibration error on the same continuous cohorts; see the [continuous trace matrix report](trace-matrix-results.md#same-view-same-action-calibration) for the full calibration breakdown.*

In these measured cohorts, no contested placement changed predicted TTFT after taking `max(compute backlog, blocks ready)`. That result is a property of these snapshots and this serial estimator, **not** a causal bound on downstream misses or evidence that link bandwidth never matters. The independent-copy hand fixture in [primary results](primary-results.md#controlled-768-mib-crossover-map-synthetic-fixture) does flip the winner. This replication does not test other copy menus, compute forecasts, offered loads, or hardware. In particular, the [qualified A100 subset](../profiles/qualification.md) retains only **14.95%** of conversation's source reusable prefix tokens under the unlimited-history audit, so it cannot tell us how often omitted long contexts would contend.

---

## Continuous vs. reset run history

Matching the measured arrival IDs does not match the execution history:

- Relative to reset at matched IDs, continuous replay gained / lost **343 / 117** on-time conversation IDs (net **+226**, **+0.1449 requests/s**) and **565 / 465** tool/agent IDs (net **+100**, **+0.0641 requests/s**), under **either** policy.
- Continuous history produced more independent-copy overlaps (`25 -> 98` conversation; `20 -> 87` tool/agent), yet still zero exposed score differences.
- In the continuous tool/agent cohort, **54 responses failed to complete**, including **35 without emitting any token**; in the other three cohorts every measured arrival completed. These are simulated service failures counted as misses, not omitted or failed runs.
- Reset runs use the registered 30 s warm-up and 30 s follow-up before draining; continuous replay starts from time zero, processes every intervening arrival through the final trace arrival, and then drains. Queue, cache, link, estimator history, and later traffic can all differ. This contrast neither isolates any single state variable nor establishes steady state.

---

## Nominal TTFT calibration (no retuning)

| Trace | History | With / without first token | Median predicted - observed (ms) | Predicted high among token recipients |
|---|---|---:|---:|---:|
| Conversation | Reset | 2,920 / 0 | +9,622.5 | 2,854 / 2,920 (97.74%) |
| Conversation | Continuous | 2,920 / 0 | +9,298.0 | 2,846 / 2,920 (97.47%) |
| Tool/agent | Reset | 8,238 / 0 | +6,899.8 | 8,089 / 8,238 (98.19%) |
| Tool/agent | Continuous | 8,203 / 35 | +14,469.5 | 8,075 / 8,203 (98.44%) |

Only rows that emit a first token enter the signed-error statistic, even if they later fail during decode. Exact prediction ties are not counted as overpredicted. This evaluates the complete serial TTFT forecast, not batching alone.

As a separate checker on the 31 tied-tick nominal winners from the post-selected primary burst ([primary results](primary-results.md#request-1076-burst-two-copies-at-the-same-tick-no-routing-flip)): the median per-ID predicted/actual ratio is **12.075**, all **31** are overpredicted, and the median signed error is **+12,917.3 ms**. That fixture is a consistency checker, not a trace-wide calibration measure.

---

## Rebuild, audit, and schema

From the project root with the pinned Rust toolchain and Python 3.11+ (standard library only). Outputs go to a fresh disposable directory; neither command modifies `target/paper/`. On an Intel Core i5-12500H, the built replay takes about 4 seconds, and the audit JSON plus CSV/SVG report use about 31 MB combined.

```sh
mkdir -p target/followup-v1
out=$(mktemp -d target/followup-v1/replication.XXXXXX)
cargo run --release --locked -- run-followup --config experiments/followup-v1.toml \
  > "$out/audit.pending.json" &&
mv "$out/audit.pending.json" "$out/audit.json" &&
python3 experiments/scripts/replication.py "$out/audit.json" "$out/report"
```

`run-followup` verifies the unchanged v1 config, baseline config, A100 profile, and both Mooncake input digests. It executes 104 resets and 4 continuous runs (it does not run the expanded trace matrix). `experiments/scripts/replication.py` independently reconstructs full arrival feeds and measured cohorts from the verified source files, validates both ledgers and same-view diagnostics, and publishes atomically to a **new** report directory. Any omitted run or block fails validation rather than silently appearing as a tie.

### Output files

- `audit.json`: Full policy ledgers and same-view diagnostics. Ledger ticks (nanoseconds) are relative to `origin_ms`; add `origin_ms x 1,000,000` to arrival, first-token, and last-token ticks before comparing clocks across runs (the report script normalizes clocks before joining). Durations and the audit's first-difference field are not re-offset. Transfer cuts record **total** full prefix blocks at the destination.
- `windows.csv`, `pooled.csv`, `paired-deltas.svg`: Within-protocol policy comparisons, calibration statistics, and funnel counts (a blank fraction denotes an undefined zero denominator). One row per block even if empty. `paired-deltas.svg` matches the checked-in `figures/replication-deltas.svg`.
- `changed-ids.csv`: Per-ID policy gains and losses (header only for v1).
- `history.csv`: Continuous minus reset comparisons at matched IDs for each policy, reporting gains and losses separately rather than only their net.
- `opportunities.csv`: Every nominal arrival with its absolute source tick, measured block if any, funnel flags, and both forecast winners.
- `runs.csv`: Full-feed pairing, first executed placement difference (blank means none), and whole-run physical delivered bytes (not bytes attributed to a single measurement interval).

### Additional verification

- After running primary `reproduce`, pass `--check-burst target/paper` to `experiments/scripts/replication.py` (using a new output directory) to check the 31-winner burst calibration fixture.
- Run the unit tests covering target edges, missing first tokens, nonzero gains/losses, and empty cohorts:

```sh
PYTHONPATH=experiments/scripts python3 -m unittest test_replication
```
