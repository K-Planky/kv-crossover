# Later-window replication at 1× (S18)

This compares the **original serial, longest-prefix** routers: nominal vs
contention-aware link forecasts. It is separate from the primary load sweep,
the designed contention atlas and the expanded trace matrix. The
[v1 registration](followup-v1.md#replication-and-source-time-boundaries-s18)
was committed before examining these windows (`3a35ede`). Both policies see
fresh state and use the same physical simulator. TTFT ≤ 1,000 ms and TPOT
≤ 100 ms when applicable; incomplete responses are misses.

## Result: no placement divergence

| Trace | History | Offered | Nominal / aware on time | Nominal / aware on-time requests/s | Aware gained / lost |
|---|---|---:|---:|---:|---:|
| Conversation | Reset | 2,920 | 1,160 / 1,160 | 0.7436 / 0.7436 | 0 / 0 |
| Conversation | Continuous | 2,920 | 1,386 / 1,386 | 0.8885 / 0.8885 | 0 / 0 |
| Tool/agent | Reset | 8,238 | 1,699 / 1,699 | 1.0891 / 1.0891 | 0 / 0 |
| Tool/agent | Continuous | 8,238 | 1,799 / 1,799 | 1.1532 / 1.1532 | 0 / 0 |

Each row covers 26 matched 60 s measurement intervals (1,560 s). No paired
execution differed in worker, action or transfer cut, including the warm-ups,
intervening arrivals and the continuous tail. All 104 policy-paired block
contrasts were zero (0 losses, 104 ties, 0 wins; min and max both 0). No
within-protocol pooled delta reached +0.1 on-time requests/s (156 net extra
successes). These are paired simulations on two released files, not independent
block-level trials or a test of statistical significance.

![All 104 paired block deltas at zero](replication-deltas.svg)

### Contention was observable but did not change a score after overlap

All counts below come from scoring **both** forecasts on each nominal arrival
view, without executing the shadow proposal. The denominator is **all measured
qualified arrivals** in that row, not the number that copied.

| Trace | History | Offered | Feasible remote plan | Independent overlap | TTFT exposed | Winner changed |
|---|---|---:|---:|---:|---:|---:|
| Conversation | Reset | 2,920 | 186 (6.37%) | 25 (0.86%) | 0 | 0 |
| Conversation | Continuous | 2,920 | 493 (16.88%) | 98 (3.36%) | 0 | 0 |
| Tool/agent | Reset | 8,238 | 206 (2.50%) | 20 (0.24%) | 0 | 0 |
| Tool/agent | Continuous | 8,238 | 451 (5.47%) | 87 (1.06%) | 0 | 0 |

In these measured cohorts, no contested placement changed predicted TTFT
after taking `max(compute backlog, blocks ready)`. That is a property of these
snapshots and this estimator, **not** a causal bound on downstream misses
or a reason to assume bandwidth never matters. The independent-copy hand
fixture does change the winner. This replication does not test other menus,
compute forecasts, loads or hardware. In particular, the
[qualified A100 subset](../profiles/qualification.md) retains just 14.95% of
conversation's source reusable prefix tokens under the unlimited-history audit.
It cannot tell us how often omitted long contexts would contend.

### Matching the cohort does not match the run history

Relative to reset at matched IDs, continuous replay gained/lost **343/117**
on-time conversation IDs (net +226, +0.1449 requests/s) and **565/465**
tool/agent IDs (net +100, +0.0641 requests/s), under **either** policy. More
independent-copy opportunities appeared, but still no exposed score differences.
In the continuous tool/agent cohort 54 responses failed to complete, including
35 without any token; in the other three cohorts all responses completed. These
are service failures accounted for as misses, not omitted or failed runs. Reset
uses the registered 30 s warm-up and 30 s follow-up then drains; continuous
replays from zero through the last arrival and all intervening requests, then
also drains. Queue, cache, link and estimator state and later traffic can all
differ. This comparison neither isolates any one state variable nor establishes
steady state.

### Nominal TTFT calibration, with no retuning

| Trace | History | With / without first token | Median predicted − observed (ms) | Predicted high among token recipients |
|---|---|---:|---:|---:|
| Conversation | Reset | 2,920 / 0 | +9,622.5 | 2,854 / 2,920 (97.74%) |
| Conversation | Continuous | 2,920 / 0 | +9,298.0 | 2,846 / 2,920 (97.47%) |
| Tool/agent | Reset | 8,238 / 0 | +6,899.8 | 8,089 / 8,238 (98.19%) |
| Tool/agent | Continuous | 8,203 / 35 | +14,469.5 | 8,075 / 8,203 (98.44%) |

Only rows with a first token enter the error statistic, even if they later
failed. Exact prediction ties are not high. This tests the whole TTFT forecast,
not batching alone. The 31 tied-tick nominal winners from the post-selected
primary burst are a separate checker: median per-ID predicted/actual ratio
12.075, all 31 overpredicted, median signed error +12,917.3 ms. That ratio is not
a trace-wide calibration measure.

## Rebuild and audit

From the project root, with the pinned Rust toolchain and Python 3.11+ (standard
library only). The new output directory is disposable; neither command writes
into `target/paper/`. On an i5-12500H the built replay took about four seconds
and the audit JSON and report together used about 31 MB.

```sh
mkdir -p target/followup-v1
out=$(mktemp -d target/followup-v1/replication.XXXXXX)
cargo run --release --locked -- run-followup --config experiments/followup-v1.toml \
  > "$out/audit.pending.json" &&
mv "$out/audit.pending.json" "$out/audit.json" &&
python3 experiments/replication.py "$out/audit.json" "$out/report"
```

`run-followup` requires the unchanged v1 config and verifies the baseline,
profile and both input digests. It runs 104 resets and four continuous runs;
it does not run the trace matrix. The report builder independently reconstructs
full feeds and measured cohorts from the verified source files, checks both
ledgers and the diagnostic, then publishes to a **new** report directory. An
omitted run or block fails validation rather than appearing as a tie.

- `audit.json`: full policy ledgers and same-view diagnostics; ledger ticks
  (nanoseconds) are relative to `origin_ms`. Add `origin_ms × 1,000,000` to
  arrival/first/last ticks before comparing clocks across runs; the report
  does this before joins. Durations and the audit's first-difference field
  are not re-offset. Transfer cuts are total full prefix blocks at destination.
- `windows.csv`, `pooled.csv`, `paired-deltas.svg`: within-protocol comparisons,
  calibration and funnel counts (a blank fraction is undefined). One row per
  block even if empty. `changed-ids.csv` lists policy gains/losses (header only
  for v1). The SVG should match the checked-in figure.
- `history.csv`: continuity minus reset at matched IDs for each policy,
  reporting gains and losses rather than only their net.
- `opportunities.csv`: every nominal arrival with its absolute tick, measured
  block if any, flags and both forecast winners. `runs.csv`: full-feed pairing
  and first executed placement difference (blank means none), plus whole-run
  physical delivered bytes, not bytes attributed to a measurement interval.

After the primary `reproduce`, add `--check-burst target/paper` to the report
builder (with a new output path) to check the 31-winner fixture. Run
`python3 -m unittest experiments.test_replication` for target edges, missing
first tokens, nonzero gains/losses and empty cohorts.
