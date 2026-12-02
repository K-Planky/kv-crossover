# Continuous 1x Trace Matrix: Compute Forecasts Helped More Than Extra Cuts

> **Summary (Paired continuous trace replay on the qualified A100 subset, full 2 x 2 x 2 factorial = 16 runs):**
> - **Largest gain came from compute forecasting:** Replacing the serial backlog proxy with scheduler-aware compute projection gained **+0.049 / +0.046 on-time requests/s** (Conversation / Tool/agent) at fixed longest menu and **+0.049 / +0.051/s** at fixed budgeted menu, while slashing same-action median absolute TTFT error from **9,298.0 to 15.5 ms** (Conversation) and **14,469.5 to 126.2 ms** (Tool/agent).
> - **Registered primary contrast (budgeted minus longest at scheduler-aware / aware):** Widening the copy menu saved **2.375 / 6.188 GiB** of physical receipt traffic inside the measured cohorts, yet netted only **+1** (`+0.00064/s`) and **+8** (`+0.00513/s`) on-time requests; strict interior cuts occurred on just **3/2,920** and **1/8,238** measured arrivals.
> - **Link forecast had zero executed effect:** Switching between nominal and contention-aware link forecasts produced **identical executed ledgers and receipt ticks** at all four fixed menu/compute settings on both traces.
> - **Useful-gain threshold:** No single-factor pooled gain cleared the predeclared **+0.1 on-time requests/s** scale (`156` extra successes).

This report presents the registered [continuous trace matrix](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29), distinct from the [held-out reset replication](replication-results.md), the [designed contention atlas](designed-results.md), and the [primary load sweep](primary-results.md). Each of the eight policies (`menu x compute x link`) replays each trace once from empty state at original (`1x`) speed and drains after the final arrival. All 16 runs share the same physical scheduler, 48 GiB per-worker KV cache, and 12.5 GiB/s link. The four serial / longest continuous cells were rerun with matrix instrumentation and match the held-out replication ledgers and physical totals identically.

The 26 fixed 60 s cohorts per trace (`1,560` measured seconds) contain **2,920** Conversation and **8,238** Tool/agent arrivals; intervening arrivals still update simulator state. Only the [qualified A100 subset](../profiles/qualification.md) is replayed (Conversation retains just **14.95%** of original reusable prefix tokens under the unlimited-history audit). These 26 blocks are not independent deployments.

![Pooled high-minus-low single-factor goodput contrasts across both traces; all points lie below +0.1 on-time requests/s](figures/trace-matrix-contrasts.svg)

---

## Goodput and physical work

Each on-time numerator counts completed requests meeting both applicable latency targets (`TTFT <= 1,000 ms`, `TPOT <= 100 ms`); divide by **1,560 measured seconds** per trace for pooled goodput. Because `aware` and `nominal` link forecasts produced **identical executed ledgers and physical receipt ticks** at all four fixed menu/compute combinations on both traces, they share a row below. That does not imply their internal forecasts or projection work were identical.

| Menu | Compute | Conversation on time (2,920 offered) | Tool/agent on time (8,238 offered) | Conversation receipt GiB (cohorts / whole) | Tool/agent receipt GiB (cohorts / whole) |
| --- | --- | ---: | ---: | ---: | ---: |
| Longest | Serial | 1,386 | 1,799 | 60.81 / 156.12 | 52.94 / 134.88 |
| Budgeted | Serial | 1,386 | 1,799 | 60.81 / 156.12 | 52.94 / 134.88 |
| Longest | Scheduler-aware | 1,462 | 1,870 | 61.56 / 135.44 | 63.19 / 136.81 |
| Budgeted | Scheduler-aware | 1,463 | 1,878 | 59.19 / 128.25 | 57.00 / 128.06 |

### Single-factor contrasts and interactions

- **Registered primary contrast (budgeted minus longest at scheduler-aware / aware):**
  - **Conversation:** Gained **63** on-time IDs and lost **62**, net **+1** (**+0.00064 on-time requests/s**). Block deltas ranged from **-0.100 to +0.067/s** (**8** negative, **9** zero, **9** positive).
  - **Tool/agent:** Gained **96** on-time IDs and lost **88**, net **+8** (**+0.00513/s**). Block deltas ranged from **-0.133 to +0.183/s** (**6** negative, **13** zero, **7** positive).
  - **Strict interior cuts:** Chosen on only **3 / 2,920** (Conversation) and **1 / 8,238** (Tool/agent) measured decisions, or **3 / 352** and **1 / 315** among eligible measured arrivals. Here *eligible* means a feasible interior extension existed on at least one worker, and *interior* means strictly beyond the resident prefix yet shorter than the largest feasible extension on the *chosen* worker. All other menu/compute cells had zero strict interior selections, except the matching budgeted / scheduler-aware / nominal cells, which selected the exact same cuts.
- **Scheduler-aware compute main effect (scheduler-aware minus serial):**
  - At fixed longest menu: **+0.049 / +0.046/s** (Conversation / Tool/agent) with either link forecast, backed by **273 gains / 197 losses** in Conversation and **396 gains / 325 losses** in Tool/agent.
  - At fixed budgeted menu: **+0.049 / +0.051/s** with either link forecast.
- **Factor interactions and threshold:**
  - The only nonzero pooled two-factor interaction is **menu x compute** (**+1 / +8** net on-time requests for *each* fixed link forecast). Every interaction involving the link forecast, including the three-way interaction, is zero.
  - None of the pooled effects reaches the predeclared **+0.1/s** scale (`156` extra successes); this is a decision threshold rather than a significance test.
  - Because these are closed-loop policy contrasts, a single changed cut can alter subsequent cache and queue state; net differences do not identify the isolated effect of one individual cut.

### Paired latency shifts, physical bytes, failures, and fallbacks

- **Paired latency shifts:** Among paired token recipients at fixed longest menu, scheduler-aware changes median TTFT by **-5.2 / -66.7 ms** (Conversation / Tool/agent); among pairs with at least two tokens in both runs, it changes median TPOT by **+0.46 / +0.64 ms**. At scheduler-aware / aware, switching from longest to budgeted produces **zero** median paired shift for both TTFT and TPOT on both traces while reducing physical receipts inside the measured intervals by **2.375 / 6.188 GiB**.
- **Byte vs. cohort attribution:** Physical bytes are counted once at **each block's receipt tick** inside `[start, end)`, regardless of when the requesting arrival occurred; whole-stream totals also include off-window and post-arrival drain receipts. By contrast, a request's latency target outcome belongs to its arrival cohort even if it finishes later.
- **Rejections and decode capacity failures:** Every measured Conversation arrival completed. In Tool/agent, serial rows had **35** rejections and **19** decode capacity failures (**35** without a first token); scheduler-aware had **26** rejections and **33** decode capacity failures at longest (**26** without a first token), and **29** rejections and **22** decode capacity failures at budgeted (**29** without a first token). None is credited on time.
- **Phase-cap fallbacks (4,096-phase budget):** Only the budgeted / scheduler-aware cells triggered fallback: per link arm, **0 measured / 1 whole-stream** in Conversation and **2 measured / 7 whole-stream** in Tool/agent. For the wall-clock CPU cost of scheduler projection and budgeted menus on fixed snapshots, see the [laptop scoring benchmark](scoring-results.md).

---

## Same-view, same-action calibration

At every serial / longest / nominal reference arrival, the scheduler-aware scorer evaluates the exact same immutable `RouterView` with the same menu and nominal link forecast. Both predicted TTFTs are compared against the observed TTFT of **the reference placement that actually ran**, not the shadow winner. Neither scorer sees future arrivals or recorded output lengths. This tests forecast accuracy on the reference action, not whether scheduler-aware chose the fastest action.

| Trace | First token / absent | Median signed error, serial -> scheduler (ms) | Median absolute error, serial -> scheduler (ms) | p95 absolute error, serial -> scheduler (ms) |
| --- | ---: | ---: | ---: | ---: |
| Conversation | 2,920 / 0 | +9,298.0 -> -14.5 | 9,298.0 -> 15.5 | 25,312.0 -> 354.0 |
| Tool/agent | 8,203 / 35 | +14,469.5 -> -123.3 | 14,469.5 -> 126.2 | 56,275.7 -> 441.3 |

Errors are `predicted minus observed`, including partial responses that emitted a first token and excluding arrivals without a first token. Zero measured reference shadows fell back to serial. Scheduler-aware projection reduced error by two orders of magnitude (see Panel B of [the funnel and calibration figure](figures/trace-funnel-calibration.svg)), yet generally predicted slightly too early: modeling the local scheduler does not reveal future arrivals or unknown output lengths.

---

## Rebuild, audit, and schema

From the repository root with the pinned Rust toolchain and Python 3.11+ (standard library only):

```sh
mkdir -p target/followup-v1
cargo run --release --locked -- run-trace-matrix --config experiments/followup-v1.toml \
  > target/followup-v1/trace-matrix.pending.json &&
mv -f target/followup-v1/trace-matrix.pending.json target/followup-v1/trace-matrix.json &&
python3 experiments/scripts/trace_matrix.py target/followup-v1/trace-matrix.json \
  target/followup-v1/trace-matrix
```

The report output directory must not already exist; move any prior output aside before regenerating. On an Intel Core i5-12500H, the built replay takes about 12 s and writes about 59 MiB of audit JSON, and report generation takes about 2.5 s. Neither command writes into `target/paper/` or executes reset windows.

`experiments/scripts/trace_matrix.py` independently verifies source line IDs, original timestamps, cohort bounds, and token counts, and emits:

- `cells.csv`: All eight policy cells per trace/block and pooled, with targets, failures, strict interior cuts and their denominators, fallbacks, latency summaries, and receipt bytes.
- `pairs.csv`: All 12 single-factor contrasts per trace/block and pooled, recording gained and lost IDs separately, net goodput deltas, useful-gain threshold checks, per-ID paired latency differences, and missing-pair counts.
- `interactions.csv`: Six two-factor conditional differences of differences and one three-factor difference per trace/block and pooled. Each factor is ordered high minus low with remaining factors held fixed (no averaging over factor levels).
- `calibration.csv`: Serial and scheduler-aware forecast errors against the single executed reference action, with absent-token and fallback counts.
- `runs.csv`: Whole-stream arrivals, fallbacks, and byte scope.
- `pooled-contrasts.svg`: Matches the checked-in `figures/trace-matrix-contrasts.svg`.

### Statistical and scope conventions

Latency medians average the two middle observations when even; p95 uses nearest rank. For paired latency contrasts, differences are computed per shared request ID *before* taking percentiles. One-token responses have no TPOT; partial responses contribute to TTFT/TPOT summaries when enough tokens emitted while still counting as failed for goodput. Empty latency samples are written blank, never zero. The full audit JSON retains every arrival's ledger and cut-menu evidence, per-block physical receipt ticks, and action-keyed reference calibration. These results describe two released Mooncake trace streams under this replay model, not fleet-wide goodput or an online serving deployment.

To run the trace-matrix reconciliation unit tests:

```sh
PYTHONPATH=experiments/scripts python3 -m unittest test_trace_matrix
```
