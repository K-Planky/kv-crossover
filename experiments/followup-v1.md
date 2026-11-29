# Follow-up registration v1 (S17)

This is a protocol, not a result. The [v1 config](followup-v1.toml) is registered
against S16 (`ef2e7647cc253bdf386c8f8f20382a02de4d5f55`). It pins the bytes of
[`paper.toml`](paper.toml), which records both Mooncake digests, the Vidur A100
table digest and all source revisions. Reuse the original two identical workers,
48 GiB KV each, 128-token prefill chunks, decode cap 8, request qualification
(positive input and output, total ≤ 8,192 tokens), capacity/admission rules,
and empty cache/queue/link and output history at each reset. No load scaling
on the traces. The shared, equally divided link remains 12.5 GiB/s for trace
runs. TTFT ≤ 1,000 ms and TPOT ≤ 100 ms (when applicable) are unchanged, as is
the +0.1 on-time requests/s useful-gain scale. An incomplete response is a miss.
Neither an eligible request's lengths nor its arrival time may vary across the
paired arms. This is the [qualified A100 subset](../profiles/qualification.md),
not the full production workloads.

Freeze v1 before executing a later-window comparison. Lock the menu, estimator
and controlled-workload implementation (or declare the serial-only cut below)
before viewing held-out policy outcomes. Only hand fixtures, designed tests and
preexisting primary outputs are development inputs. Any correctness-driven
protocol change needs a new version, an explanation and new run labels. Never
overwrite `target/paper/` with follow-up outputs. Use `target/followup-v1/`.

## Replication and source-time boundaries (S18)

At original speed compare **serial, longest, nominal** to **serial, longest,
aware** on both traces. Pair their offered streams, in source file order for
tied ticks. Select *all* complete 120 s blocks starting at 300,000 ms, the end
of the primary follow-up. In each row below the three half-open intervals are
`[reset, measure start)`, `[measure start, measure end)`, and
`[measure end, feed end)`. In reset runs, translate event times back by adding
the reset time before any absolute-time join. Drain after the feed ends.

| Block (1-based) | Reset (ms) | Measure start (ms) | Measure end (ms) | Feed end (ms) |
|---:|---:|---:|---:|---:|
| 1 | 300000 | 330000 | 390000 | 420000 |
| 2 | 420000 | 450000 | 510000 | 540000 |
| 3 | 540000 | 570000 | 630000 | 660000 |
| 4 | 660000 | 690000 | 750000 | 780000 |
| 5 | 780000 | 810000 | 870000 | 900000 |
| 6 | 900000 | 930000 | 990000 | 1020000 |
| 7 | 1020000 | 1050000 | 1110000 | 1140000 |
| 8 | 1140000 | 1170000 | 1230000 | 1260000 |
| 9 | 1260000 | 1290000 | 1350000 | 1380000 |
| 10 | 1380000 | 1410000 | 1470000 | 1500000 |
| 11 | 1500000 | 1530000 | 1590000 | 1620000 |
| 12 | 1620000 | 1650000 | 1710000 | 1740000 |
| 13 | 1740000 | 1770000 | 1830000 | 1860000 |
| 14 | 1860000 | 1890000 | 1950000 | 1980000 |
| 15 | 1980000 | 2010000 | 2070000 | 2100000 |
| 16 | 2100000 | 2130000 | 2190000 | 2220000 |
| 17 | 2220000 | 2250000 | 2310000 | 2340000 |
| 18 | 2340000 | 2370000 | 2430000 | 2460000 |
| 19 | 2460000 | 2490000 | 2550000 | 2580000 |
| 20 | 2580000 | 2610000 | 2670000 | 2700000 |
| 21 | 2700000 | 2730000 | 2790000 | 2820000 |
| 22 | 2820000 | 2850000 | 2910000 | 2940000 |
| 23 | 2940000 | 2970000 | 3030000 | 3060000 |
| 24 | 3060000 | 3090000 | 3150000 | 3180000 |
| 25 | 3180000 | 3210000 | 3270000 | 3300000 |
| 26 | 3300000 | 3330000 | 3390000 | 3420000 |

Both files' last source arrival is at 3,536,999 ms. No reset run uses the final
partial block (from 3,420,000 ms). The second protocol is a continuous replay
from zero, with **all** qualified arrivals including that tail and every gap
between measurement intervals, then drain. Summarize the same 26 measurement
intervals. Do not pool repeated IDs across reset and continuous runs. The two
protocols can differ in queue, cache, history and traffic after the regular
follow-up; they do not distinguish which of these caused a difference.

For each trace and protocol, report per-block goodput, offered, on-time IDs
gained/lost, and the range and plot of paired deltas. Pooled delta is
`(gained − lost) / 1,560 s`; 156 extra successes give +0.1 requests/s. Keep
empty windows explicit and label missing/failed runs as incomplete, not ties.
Report nominal's selected prediction paired to its observed TTFT by ID:
counts with/without a first token, median signed error (predicted − observed,
ms) and fraction overpredicted among token recipients. The 31 already published
burst winners (median predicted/actual ≈ 12.08) are a checker, not a calibration
cohort. These blocks are not independent trials or separate deployments.

**Same-view diagnostic.** On the nominal stream score both forecasts on each
fresh view; never execute the shadow aware winner. Keep source ID, tick, cohort
flag, and both winners (worker/action/total cut, predicted TTFT; blank if no
candidate). Count arrivals, not candidates. Report each of these nested counts
using measured qualified offered arrivals as denominator (undefined if zero):

1. Offered, including rejections.
2. At least one feasible remote plan (a join-only plan qualifies).
3. At least one such plan overlaps an active physical batch it does **not** join.
4. At least one of those contested plans has a different predicted TTFT after
   `max(backlog, blocks_ready)`, not just a different blocks-ready prediction.
5. The exposed arrival's winner differs in worker, action or total transfer cut.
   A different prediction for the same placement is not a flip.

Compare the *executed* placements separately across the full paired ledgers;
report their first difference (including warm-up) or none. A shadow choice
difference on nominal state is not an outcome or a bound on downstream harm.

**Registration check (no new comparison):** From the root, run the gate below
and `cargo test --locked`. The gate verifies digests and block counts using
source metadata. It only replays the original paper windows, at the paper
loads, with the nominal diagnostic off and on, plus the request-unique 1×
tool/agent window at 120,000 ms. Write a temporary file first so a failed
check does not replace the prior CSV:

```sh
mkdir -p target/followup-v1
cargo run --release --locked -- check-followup --config experiments/followup-v1.toml \
  > target/followup-v1/gate-opportunities.pending.csv &&
mv target/followup-v1/gate-opportunities.pending.csv target/followup-v1/gate-opportunities.csv
```

The fixture CSV has one row per arrival (includes warm-up and follow-up); the
`measured` flag selects the denominator. The contested hand test flips; request
1076 is contested, but both forecasts select A, 14 blocks, 20,773,987,577 ns
predicted TTFT (10 vs 20 ms to receive, both hidden under backlog). The unique
control has no remote plans. This command cannot execute held-out windows or
write to the primary outputs. The grid below is registered here; this gate is
not yet a matrix runner.

## Routing changes (S21–S25)

- **Menu:** keep the old longest-only menu exactly (feasible local actions plus
  the old longest extension, if feasible). Budgeted adds every feasible cut at
  a full-block boundary beyond the resident prefix per destination. The cut is
  the total target prefix, not a count of new blocks. Admit using contiguous
  local, joinable or source-resident blocks and room for pins, reservations,
  suffix and first token; stop matching at the first missing block. Join a
  physical batch once even for several blocks; no partial-batch availability
  or prefill on missing context. Revalidate the selected cut without rerouting
  when stale. Keep physical compute and link behavior the same for both menus.
- **Score/ties:** lowest predicted TTFT, then avoid starting a new physical
  batch, then worker A before B. For any remaining budgeted ties prefer fewer
  new bytes, then local before transfer and increasing total cut. Use the same
  tie rule after fallback. Check that adding options cannot raise the minimum
  *predicted* TTFT; no such assertion is made about outcomes. The four-block
  hand fixture must independently measure 90/80/70/80/90 ms at k=0…4 and
  deliver `k × 64 MiB`; a receipt tied with B's real 40 ms in-progress phase
  is visible before dispatch. These are synthetic costs, not profile timings.
- **Link forecast:** nominal sums the required joined remainders and new bytes
  at the idle rate. Aware models equal sharing of the observed remaining bytes
  of all active batches and the proposed new batch, assuming no further starts.
  These change predictions only. Both policies join and run on the same link.
- **Compute forecast:** serial sums remaining profiled prefill and estimated
  singleton decode service of visible jobs; combine backlog with block readiness
  using `max`, then add the proposed suffix and first decode. Scheduler-aware
  instead projects only until the proposed first token. Derive in-phase
  residuals from elapsed time and phase shape using the public profile; an
  undispatched phase has no residual. Use scheduler turn, capped rotating
  decode order and oldest-ready bounded prefill. Add pending jobs (including
  the proposal) when all their dependencies are forecast ready in that link
  arm. Account for the proposed batch in the aware forecast of pending jobs;
  nominal still ignores unrelated batches. At same-tick completions publish
  work then receipts before dispatch, breaking receipt ties by batch start
  order and then waiter admission order. Estimated outputs free decode slots;
  don't predict actual KV release times or future capacity failures.
- **Information and budget:** both compute arms use the existing global
  completed-output mean (ceiling; initial value 1), subtract emitted counts,
  and clip estimated remaining demand to the context with at least one token
  for live jobs. No future arrivals, unseen joins, recorded output lengths,
  or event-heap access. Check that altering hidden output lengths while holding
  observable history fixed leaves views and decisions unchanged. Budget at
  most 4,096 projected phases **total per arrival across candidates**, counting
  the residual phase when processed. If a forecast would need another phase,
  fall back to serial for the **whole** arrival; log fallback and count its
  fraction. Never drop a candidate or mix complete with partial estimates.
  Check exact known-demand/no-future fixture timing and evaluate errors on
  common actions, not different policy winners.

## Designed workload and traffic grid (S26–S27)

Use the pinned A100 profile and baseline physical parameters except link rate.
This is a designed workload, not a reshuffling of Mooncake. Start each run
empty. Use one-based IDs in the following order; all times are ms, inputs and
outputs are token counts. Family `f` has the ordered 12 full block hashes
`100*f+1 … 100*f+12`. Family 4 is for background traffic only.

| IDs | Times | Placement | Prompt / output |
|---|---|---|---|
| 1–4 | 0, 1000, 2000, 3000 | Forced A | Families 1–4 respectively, 6144 / 1 |
| 5 | 4000 | Forced B | Unrelated neighbor prefix (hash 900001), 512 / 1 |
| 6 | 4900 | Forced A | Unrelated long prompt (hashes 910001…910016), 8065 / 64 |
| 7 | 4900 | Forced B | Same prompt as 5, 512 / 256 (decoding neighbor) |
| 8–16 | See below | **Routed**, all counted | Three same-family arrivals per group |

The three groups start at 5,000, 5,500 and 6,000 ms. Use the family order in
v1 for each registered seed tag (these explicit permutations need no runtime
RNG). Within each group the three offsets are 0, 0 and 25 ms, in ID order;
inputs are 6472, 6528 and 6592, outputs 96, 64 and 32. Append distinct partial
tail hashes `100*f+13`, `+14`, `+15` to that group's full hashes. Only arrivals
in `[5000,8000)` are counted (fixed three seconds). No further arrivals; drain
all work. Verify immediately before ID 8 that A owns all four warmed prefixes,
B has none of them, and ID 7 is already decoding. Verify matched IDs/times and
initial-state digest within each matched group before injection.

Immediately before scoring ID 8 at 5,000 ms: inject nothing, or start one
physical A→B batch of family 4 (independent), or start one for ID 8's family
(joinable). Both injections send 12 × 64 MiB, pin source/reserve destination
until receipt, and add no worker job. Release source pins even if nobody joins.
Log setup bytes separately from routed copies and any joined bytes; each receipt
counts once. There is no no-overlap guarantee in the no-injection run after the
policies start generating traffic. Verify actual exposure/joins; if the desired
case is absent, record that result rather than picking a new seed or workload.

Run 0.5, 1, 2 and 12.5 GiB/s; the first three bracket the no-queue break-even
of ≈0.90 GiB/s (0.75 GiB / 0.834695791 s of cold-prefix prefill saved), and the
last is the baseline. Run every menu × compute × link cell from fresh state
through drain (96 executions per ordering; 288 total). Show cuts, TPOT/TTFT,
neighbor token gaps and physical MiB alongside gains/losses and on-time
requests/s. Report paired per-ID TTFT delta median/nearest-rank p95 among pairs
with tokens and counts missing either token. Show per-ordering paired deltas
and ranges, including overload or ties, not independent-deployment error bars.

## Continuous trace matrix and interventions (S28–S29)

Use the full factorial on both continuous 1× streams and the same 26 measured
cohorts, not the reset cohorts as extra samples. Primary expanded contrast is
**budgeted − longest at scheduler-aware/aware**. Also report scheduler-aware
minus serial holding menu and link fixed, and aware minus nominal holding menu
and compute fixed, plus menu effects at the remaining fixed settings. Report
interactions as differences of these paired differences, within each trace;
do not attribute the diagonal old-to-new change to any single factor. Include
strict interior cuts (beyond local reuse, short of the maximum feasible cut for
that destination) per offered and per eligible arrival (has a feasible interior
cut). Report gains, losses, misses, paired latency and physical bytes; for
cohort byte counts assign a delivery once by its receipt time, and separately
report whole-stream bytes. For calibration on serial/nominal reference views,
score the same executed action in both compute arms with the link forecast
held nominal and compare each estimate against its ledger time; count absent
first tokens and fallback separately. Compare outcomes to the frozen useful-gain
scale, not a significance test.

The single trace teaching case is post-selected tool/agent 1076 in the primary
1× nominal window at 120,000 ms. Force each feasible placement in separate
reruns from the same warm-up, with nominal continuation; check effects on 935.
For the distinct placement-regret sample, use the first measured arrival with
at least two feasible `(worker, cut)` placements on serial/nominal reference
state in reset blocks 1, 11 and 21 per trace. If none, record empty; no substitute.
Rerun from the same history for each feasible placement with nominal continuation;
forcing its own winner must reproduce the reference. Regret is observed chosen
TTFT minus the fastest successful branch TTFT, only when both are defined. Keep
no-token/all-failed cases, explicit ties and downstream net on-time changes.
Report simulated alternatives, not an oracle policy or fleet-wide regret.

**Resource/cut rule.** One laptop, one simulation thread per run: 104 reset
runs and four continuous for replication, 288 short designed runs, then 16
continuous trace cells total for the matrix (reuse the four only if revision and
settings match). The regret sample is at most six cases, at most 32 placements
per case (two workers, 15 full blocks plus local each). If scheduler-aware
misses the day-3 implementation gate, declare the cut before any matrix outcomes:
run only the serial slice (144 designed, eight continuous trace cells total),
mark the primary expanded contrast and scheduler interactions unavailable, and
do not redefine them. Prefer dropping the 100 ms telemetry stretch, then broad
regret sampling, then CPU benchmark detail before cutting the single trace and
hand demo. Measure scoring CPU work separately in a release build on fixed
views (winner checks, candidates/phases, median/p95, fallback). Never put wall
clock measurements in simulated timings. Keep failed/incomplete cells visible.
