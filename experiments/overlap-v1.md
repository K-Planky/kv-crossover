# Destination-overlap study, v1 registration (S33)

**Go for a small controlled study.** This is a preregistration, not a result.
The [v1 contention grid](designed-results.md) varied link traffic and found no
interior selections, but did not cross destination busy work with rate. The
[trace matrix](trace-matrix-results.md) found four interior selections at the
primary forecast pairing and small goodput changes at the original rate. The
[reset regret sample](placement-regret-results.md) contained no remote cuts.
The [scoring benchmark](scoring-results.md) supports using a bounded scheduler
projection, but shows that a fallback can occur for the larger menu. This
study tests a mechanism those experiments did not isolate. It cannot measure
trace prevalence, undo v1, or establish a production win. Telemetry staleness
(S32), fresh trace validation and a new CPU benchmark are out of scope.

[The frozen TOML](overlap-v1.toml) pins the pre-study code revision, exact A100
CSV and paper config, unchanged two workers (48 GiB KV each), 8,192-token
context, 512-token/64 MiB KV blocks, 128-token chunks, decode cap of eight and
TTFT/TPOT targets of 1,000/100 ms. The run budget is 18 reference replays plus
252 forced branches (14 per cell) for S34, then 36 policy replays for S35,
not counting required verification reruns. Each drains a ten-request feed.
This fits the laptop and leaves mechanism and policy analysis to separate
sessions. No writes to `target/paper/` or `target/followup-v1/`. Reserve
`target/overlap-v1/forced/` and `target/overlap-v1/paired/` for the later runs.

## Feed and grid

Start empty and use the ten rows in TOML order at their replay-relative times.
Within a family, full block hashes are `1000 × family + block_index` with
one-based indices. A partial tail has the distinct hash
`1000 × family + 100 + request_id` and is not reusable. Before the probe, force
the registered worker and use its resident prefix if any; no setup copies,
no synthetic cache state and no special estimator injection. ID 1 supplies
A's twelve probe blocks; B is cold for the probe, but ID 2 supplies a local
prefix for its long decoder, ID 3. Both warm-ups emit 128 tokens and finish
before ID 3 arrives. ID 4 keeps A's compute busy with a disjoint prompt from 4,995 ms;
A remains a legal local-reuse placement. The independent B prompt, ID 5,
varies **only** in input length (128, 1,536, 4,096 tokens), at the same time
with one output token. In each rate × busy cell both policies and every
intervention receive the same rows, times and lengths. The probe is ID 6,
6,472 input tokens at 5,000 ms. ID 3's pre-probe visible state and A's pre-probe
state match across cells. There is no injected traffic or stale report.

Rates are 0.375, 0.5, 0.625, 0.875, 1.25 and 12.5 GiB/s. At depth `k`, the
`k`th copied block removes four 128-token prefill chunks. Summing those costs
from the pinned table at each of the twelve cache depths gives
63.048–74.055 ms/block; the block alone breaks even at roughly 0.844–0.991
GiB/s. If a singleton neighbor decode interleaves with each prefill, four
10.771 ms steps at the neighbor's 512–895-token contexts put the marginal
service band near 0.534–0.589 GiB/s instead. This is an estimate of the work
traded, not a prediction of TTFT: final decode batching, queue order and
exposed versus hidden copy time can change the trade. The grid brackets both
bands and includes the original idle-link rate, without testing routing
outcomes to pick points.

Only IDs 1 and 2 have completed at the probe, giving the existing estimator
an observed mean of 128. ID 3 really generates 384 tokens, so the estimator
sees `max(1, 128 − emitted)` remaining at the probe (also context-capped),
not the actual residual. It can retire that decoder too early during a long
projection. ID 5 actually leaves after its first decode; the estimator
likewise does not know this at the probe. The design keeps ID 3 decoding past
the reference busy end in every cell, not necessarily through all later work.
Both arms use the same live history estimator; after
placements diverge their subsequent histories may differ.

### Overlap classification (set before outcomes)

On the **zero-copy B reference branch**, ID 6 joins the ready queue behind
ID 5. Define B's reference busy end as the published decode completion
immediately following ID 5's last prefill (IDs 3 and 5 share the batch). This
is the first tick when it could dispatch the cold probe's prefill. It is not
the actual prefill dispatch of every alternative. Every legal B cut still
leaves a suffix. Receipt cannot jump ahead of the older ready prompt, and the
first continuation arrival (6,250 ms) is after the busy end in every cell.

Use each cut's **own** branch. At the probe there are no in-flight batches and
B's positive extensions `k=1..12` each launch one batch of `k × 64 MiB`.
It is usable by the busy end if its full batch is visible then, including a
same-tick receipt published before dispatch. Classify the cell by the count
of such cuts: `none` (0), `some` (1–11), `all` (12). A missing extension set
would be ineligible, not `none`. Before the busy end, the batch has no
competitor, so classify via `probe + ceil(bytes × 10^9 / rate)` and cross-check
receipts through that marker. If this idle-link tick lies after the marker,
it establishes noncoverage, **not** the realized receipt time under later
routing and contention. All blocks of a physical batch release together.

### Setup-only verification

From the repository root with the pinned Rust toolchain:

```sh
cargo run --release --locked --example check_overlap
```

The example checks the frozen TOML and prose digests, baseline/config pins and
schema, then emits CSV to stdout only after verifying the full grid. It reads
no trace, scores no action and runs no continuation. Each witness stops on
the setup-work busy marker, before any probe prefill or decode. The rows are
pre-decision state checks, busy-end and required/witnessed receipt ticks,
not cut timings. An empty witnessed receipt means it did not arrive by busy
end. No registered receipt ties the marker exactly; the general tie rule
above still applies. No experimental outcomes have been opened.

| B setup prompt | Busy time remaining at probe (ms) | Cuts covered, in ascending rate order |
| ---: | ---: | :--- |
| 128 tokens | 23.039226 | 0, 0, 0, 0, 0, 4 |
| 1,536 tokens | 322.929683 | 1, 2, 3, 4, 6, 12 |
| 4,096 tokens | 885.322426 | 5, 7, 8, 12, 12, 12 |

This gives 5 `none`, 9 `some` and 4 `all` cells. ID 3 has emitted 9 tokens
at the probe in every cell; by busy end it has emitted 10, 21 or 41.

The probe's projected-phase budget is bounded without scoring. A has at most
63 setup chunks plus 3 probe suffix chunks, so at most `2 × 66 + 1 = 133`
phases including decode turns. B has at most 32 setup chunks plus 51 probe
chunks; while a prompt is ready, at most one decode turn can precede each
prefill and one can follow the last. Only after the old B prompt finished
and while the proposed copy is pending can B take extra decode-only turns.
Both older decoders fit in a batch, and neither has estimated remaining
length above 128. Thus even counting the running phase, B uses at most
`2 × (32 + 51) + 1 + 128 = 295` per candidate. Summing across the largest
menus gives `133 + 2 × 295 = 723` (longest) and `133 + 13 × 295 = 3968`
(budgeted), both below the **shared** 4,096-phase cap. The CSV also gives the
tighter bound for each busy row. This does not assume a bound on later
policy-diverged views; record fallbacks for every routed arrival in S34/S35.

## S34: forced branches and reference

The unmodified reference uses **longest / scheduler-aware / contention-aware**
for every offered arrival after setup, including the probe (existing scores
and tie-breaks). For each cell rerun from empty state, compare all pre-probe
events and the full view, force exactly one legal `(worker, prefix)` at the
probe, then resume the same reference policy through drain. Verify feasibility
with the budgeted view even for a reference-menu-excluded cut. Use the same
reference ledger instrumentation for every branch. Expect one A local reuse,
B cold, and the twelve B copies. Retain all ties, no-token and incomplete
branches; if legality/setup differs, report it rather than substituting cells.
Forcing the reference's own placement must reproduce its event stream and
ledger exactly, not merely the probe TTFT.

Verify each branch's overlap classification against executed receipts. For
adjacent legal B cuts, reconcile the change in required readiness, first
prefill dispatch and first-token tick against the events and timing table.
Attribute to exposed copy wait versus saved prefill only where the queue and
decode events support it; distinguish altered queue order and decode. Reconcile
at least one partial-overlap boundary cell in full. Report physical bytes for
the focal batch and entire drain, focal TTFT and status, neighbor gaps, and
per-ID continuation outcomes versus the unmodified reference. For the focal
mechanism, compare the fastest strict interior B cut (at least one block past
local, short of the longest feasible copy) to **both** B endpoints; report the
best among both workers separately. Measure a strict win at tick resolution,
and call it practically meaningful only if it saves at least **20 ms against
each endpoint**. This comparison needs first-token times for the interior and
both endpoints; incomplete responses with a first token can enter TTFT results
but are marked incomplete, and missing token comparisons stay undefined. Keep
raw tied ranks and outcomes even if the practical criterion is not met.

## S35: paired policy verdict, regardless of S34's winner

After S34 verification, replay the entire crossed grid twice per cell (one
per menu). Only the menu changes; both use the unchanged scheduler-aware
compute and contention-aware link forecasts. Let each arm route IDs 6–10
from its own state; no override or shadow winner. Declare rate/busy cells,
not individual requests, as the grid units. Report every cell, followed by
equally weighted slices (`none`, `some`, `all`) and full-grid totals. These
are controlled scenarios, not independent deployments. The **primary benefit
slice is `some`**, defined solely by the setup witness. Report chosen cuts
and predict/execute distinction, rejections and decode capacity failures,
TTFT/TPOT (missing counts and paired changes where defined), and receipts
through drain, counting each received block once. Focal TTFT/TPOT refer to
ID 6; the offered cohort (IDs 6–10, `[5000,7500)` ms) is followed through
completion and divides on-time counts by 2.5 s per cell (sum durations when
pooling). Use the existing ledger's on-time rule; failures count as misses
and a completed one-token response only needs TTFT. Report per-ID gains and
losses even when they net to zero. ID 3 is not in the goodput denominator.
For neighbor ID 3 report the count, nearest-rank p95 and maximum of consecutive
token gaps whose two token ticks are both at or after the probe tick (including
drain); compare each branch/arm using that same filter and report missing data.

Call budgeted routing useful on this grid **only** if it chooses at least one
strict interior probe cut in the partial-overlap slice and meets either
predeclared benefit path (positive benefit means improvement over longest):

- **Latency path:** mean paired focal TTFT benefit ≥20 ms across all partial
  cells, and full-grid total physical bytes through drain do not increase.
- **Byte path:** mean physical saving across all partial cells ≥64 MiB per
  cell (all receipts through drain), with mean paired focal TTFT regression
  there ≤5 ms and no increase in full-grid total physical bytes.

Both paths require **all** full-grid guards, including outside the primary
slice: a first token for both probes in each cell, no cell with focal TTFT
regression >20 ms, negative net on-time delta, or a newly incomplete measured
ID (rejection or decode capacity failure where the same ID completed under
longest). Neighbor p95 gap regression must be ≤5 ms and max gap regression
≤25 ms in each cell, with a completed neighbor and nonempty gaps in both arms.
No dropping failing cells, missing values, or first-token ties. Report which
thresholds passed or failed even if the overall verdict is not useful or is
inconclusive. A faster force at a focal arrival does not imply policy gain.

If either arm falls back on any routed arrival, report the cell, request ID,
arm, phase count and whether both arms fell back. Retain the replay and
outcomes but withhold a grid-wide **menu-only** verdict: asymmetric fallback
is not solely a menu effect at fixed realized compute, and even symmetric
fallback is not the registered scheduler-only comparison. Record unavailable
controls or missing verdict metrics as limitations rather than replacing cells
or loosening guards. Decision CPU overhead is not a measured outcome here.

Both later steps must refuse drift in the registered inputs, require
byte-identical deterministic reruns and audit the untouched primary and v1
outputs. Use separate output locations and do not publish partial audits as
complete. Report no-wins and ties as results. A post-freeze correctness fix
requires a new protocol version and explicitly labeled reruns.
