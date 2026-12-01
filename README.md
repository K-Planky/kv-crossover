# KV crossover

The first experiment measures how many prompt tokens a second request can reuse
if the first prompt is resident. The two records in
[`examples/mooncake-pair.jsonl`](examples/mooncake-pair.jsonl) are the example
from the [Mooncake FAST ’25 trace guide](https://github.com/kvcache-ai/Mooncake/blob/df19e4eeb8bf49836f3612d8eb7b5b76fa757ee2/FAST25-release/README.md),
serialized one request per line. They are not a workload replay.

From the project root with [rustup](https://rustup.rs/) installed:

```sh
cargo run --locked -- prefix examples/mooncake-pair.jsonl
# reusable_tokens=6144 local_tokens=328
```

The matcher compares hashes in order until the first difference. Only full
512-token blocks from both prompts qualify. Here 12 blocks match; the remaining
328 of the arriving prompt’s 6,472 tokens need local processing.

All four routers use two identical single-A100 workers. The
[hardware qualification](profiles/qualification.md) explains why the H200
attention measurements are insufficient, which arrivals qualify and how
much potential prefix reuse is lost. The [profile guide](profiles/README.md)
documents the predictor and how to regenerate its timing table.

## Reproduce the crossover and trace comparisons

Use a checkout with a native linker and rustup. Allow network access to install
the pinned Rust toolchain and locked crates on first build (or cache them
beforehand). The two FAST ’25 inputs in `data/mooncake/` and the A100 timing
table in `profiles/a100.csv` are already here; no GPU, Vidur installation,
trace download or Python packages are needed. Use Python 3.11+ for the checks.
From the repository root:

```sh
cargo run --release --locked -- reproduce --config experiments/paper.toml
```

After the command reports **Complete results**, reconcile its output:
```sh
python3 experiments/check_comparison.py
python3 experiments/check_burst.py
python3 experiments/check_boundary.py
```

**Five-minute demo:** Start with the 12 matching blocks above. Show the idle
and contested cells below in `crossover.svg`: the same bytes take twice as
long with an independent copy. Next open the two goodput SVGs: the predicted
advantage doesn't materialize on either cohort. Zoom in on 1076 in
`burst-nominal.svg` to see why, then finish with the timestamp and stale-report
limits below. On an i5-12500H the release replay takes about one second once
built; allow extra time for the first compile and downloads.

**Reruns and cleanup:** Replay writes a sibling `paper.pending/` first. Input
failure leaves the previous published directory untouched; don't present that
directory as the result of the failed attempt. On success the old complete set
moves to the first unused `paper.previous-N/` and the new set becomes
`target/paper/` with a `COMPLETE` marker. Use one writer per destination.
Move unmarked older outputs aside first. After an interruption, stop any writer,
inspect and move the pending directory aside, then rerun; a numbered backup
may hold the last published run. To rehearse from scratch, save any results
you want **outside** `target/`, then run `cargo clean` and reproduce again.
With the default build directory this removes generated paper results and
backups as well as compiled artifacts, not tracked inputs.

Open `target/paper/crossover.svg`. Its companion CSV records all three observed
TTFTs in nanoseconds, not router scores. Each cell replays the same arrival
three times from fresh state: A holds the 12 shared blocks, B starts cold and
free. The synthetic service table fixes tail processing plus first decode at
10 ms and cold service at 100 ms. A fully cached background request on A
supplies the indicated backlog (absent at zero). In the second panel a distinct
768 MiB delivery shares the link from arrival and adds no compute work.
At 12,800 MiB/s and 100 ms backlog, wait/copy/recompute take 110/70/100 ms
idle and 110/130/100 ms contested. At 20 ms backlog waiting costs only 30 ms.
The map gives one winner per sampled point, not a continuous boundary.

## Offline decision microscope

```sh
python3 experiments/microscope.py target/microscope
```

Open `target/microscope/index.html` without a server. Pick a prefix cut before
revealing the forecasts and forced replay results, first for the four-block
hand fixture and then for tool/agent request 1076. The build includes CSVs and
static SVGs. See the [demo and audit guide](experiments/microscope.md) for the
1280×720 rehearsal, fallback, and how to inspect another arrival. The
[release rehearsal guide](experiments/rehearsal.md) links the full rebuild,
records what was verified, and walks through the evidence in five minutes.

## Preregistered follow-up

The optional [destination-overlap registration](experiments/overlap-v1.md)
crosses real simulated destination work with link rate. The setup-only command
checks the overlap regimes without measuring cut latency or routing outcomes.
The [forced-cut results and rebuild command](experiments/overlap-forced-results.md)
show where an interior cut beats both destination endpoints and what changed
in the event ledger. The [paired policy results](experiments/overlap-paired-results.md)
show why that destination-only win did not translate to a routing benefit:
the two menus chose the same placements in all 18 cells. This separate
study does not change the primary reproduction or the experiments below.

The [source-queue registration](experiments/overlap-source-v1.md) extends
that grid with real work ahead of the source blocker. Its setup-only audit
checks the matched controls and scheduler phase budget. The separate
[source-queue forced results and rebuild command](experiments/overlap-source-forced-results.md)
show where an interior cut became fastest across both workers: seven of 54
cells, none of them on time for the probe. In the separate
[paired source-queue replays](experiments/overlap-source-paired-results.md),
the wider menu found all seven cuts and saved first-token time and bytes on
the registered slice, without increasing on-time goodput.

The [follow-up protocol v1](experiments/followup-v1.md) freezes a later-window
replication and a separate prefix-budget experiment. Its `check-followup`
command checks the opportunity diagnostic on the **original** windows only;
it does not report later-window outcomes or change `reproduce`.

### Later-window replication (held-out trace blocks, 1×)

The [replication results and rebuild instructions](experiments/replication-results.md)
cover 104 reset runs and four continuous runs on the qualified A100 subset.
The original longest-prefix, serial policies tied in every measured block.
`run-followup` emits the paired ledgers and nominal same-view diagnostics;
it does not run the expanded trace matrix or write primary outputs.

### Continuous trace policy matrix (held-out cohorts, 1×)

The [trace matrix results and rebuild instructions](experiments/trace-matrix-results.md)
cover all 16 continuous v1 runs and pair one factor at a time. Scheduler-aware
compute gave the largest pooled gains, neither trace reached the predeclared
+0.1 on-time requests/s scale, and changing only the link forecast did not
change outcomes. `run-trace-matrix` is separate from both the reset replication
and primary reproduction.

### Scoring cost on fixed arrival snapshots

The [laptop scoring benchmark](experiments/scoring-results.md) times the four
original scorers and eight matrix variants on common snapshots. Scheduler
projection costs roughly an order of magnitude more than serial scoring here.
See `bench-scoring` for the per-view audit and reproduction command. These
wall-clock measurements are separate from simulated service and goodput.

### Placement regret (registered reset sample, 1×)

The [placement-regret results and rebuild instructions](experiments/placement-regret-results.md)
compare every feasible forced placement for six arrivals chosen by the v1 rule.
These are same-history simulated alternatives under nominal continuation, not
policy outcomes. The audit includes all eight predicted rankings, measured
first-token regret, and on-time changes for other and already-active requests.

### Controlled contention setup check (designed, A100 timing)

```sh
cargo run --release --locked -- check-designed --config experiments/followup-v1.toml
```

This checks the [registered workload](experiments/followup-v1.md#designed-workload-and-traffic-grid-s26s27)
without reading either trace or comparing routing policies. It starts each of the
36 setup checks empty, warms A by computing four distinct 12-block prefixes,
and starts neighbor 7 on B before the probe at 5,000 ms. Only IDs 8–16 are
measured, in a fixed three-second window. The JSON includes paired IDs/ticks and
a pre-injection digest of both workers' cache and scheduler state (compare with
the same build). Work drains even after the measurement window closes.

For this check only, tied arrivals 8 and 9 both request B/12; other measured
arrivals use local-only routing. On the 12.5 GiB/s link, both join the same
injected delivery in the joinable arm (receipt at 5,060 ms, 768 MiB injected,
zero routed). Without injection, ID 8 starts the same-sized delivery and ID 9
joins it. The independent injection and the routed delivery instead finish
together at 5,120 ms and each send 768 MiB. Joined remainders in the JSON are
work already on the link, not new bytes, and can be seen by more than one
waiter. Receipt times come from the event log. These are setup checks, not
claims about the choices policies will make on this workload or on real traces.

### Controlled policy atlas (designed, A100 timing)

The [designed results and rebuild instructions](experiments/designed-results.md)
cover all 288 v1 policy runs. The atlas pairs menu, compute forecast, and link
forecast one factor at a time and shows chosen probe cuts, observed latency,
deadline successes, neighbor token gaps, and physical bytes. `run-designed`
uses only the designed workload and verified A100 profile; it does not run the
later-window trace comparison or change primary outputs.

### Four-block hand fixture (synthetic)

```sh
cargo run --release --locked -- prefix-oracle
```

The CSV on stdout reports **observed** TTFT in ns and physical bytes delivered.
Each row starts from fresh state and forces worker B to use exactly that many
of the four complete blocks at A (0 means recompute). Add `--cut 2` for one
row; `--cut 5` fails with a nonzero exit and no CSV.

One cached background request starts decoding on each worker at 1 ms; their
non-preemptible phases last 120 ms on A and 41 ms on B. The probe arrives at
2 ms while both phases are running. The idle link takes 20 ms per 64 MiB block.
Each untransferred block adds four 2.5 ms prefill chunks; a partial tail and
first decode add 6 ms and 4 ms. These costs are constructed, not A100 timings.
The five forced cuts yield **90/80/70/80/90 ms** and `k × 64 MiB`. At two blocks
the copy and B's background phase both finish at 42 ms on the event clock;
both completions are applied before B dispatches the probe's first chunk.
These forced measurements check the executor; they are not trace evidence.

To compare the serial router's predicted alternatives on this fixture:

```sh
cargo run --release --locked -- prefix-oracle --scores
```

This separate CSV marks the selected row for each menu and link forecast. It
logs the destination, total complete blocks used there (including resident
blocks), new physical bytes, and the number and remaining bytes of distinct
joined batches. Joined bytes are observed work already in flight, not new
traffic. Predicted backlog, block readiness and TTFT are all durations in ns
from the arrival. Both forecasts agree here because the link starts idle.
The longest menu selects all four blocks on B (90 ms predicted); the budgeted
menu selects two (71 ms predicted, 70 ms in the forced run). The serial
backlog counts B's full 41 ms of decode work instead of the 40 ms still left.
Scores use `max(backlog, block readiness) + suffix prefill + first decode`.
Ties prefer no new batch, then worker A, then fewer new bytes, then a local
action before transfer and a smaller total cut. A larger menu cannot increase
the minimum **predicted** TTFT on the same snapshot; that does not guarantee
better measured service.

The replay library exposes the copy menu on each destination in `RouterView`.
`CopyMenu::Budgeted` lists every feasible total cut beyond the resident prefix,
in increasing order. It stops at the first block that is neither resident,
joinable, nor available at the source. Each plan records new physical bytes,
resident blocks to pin, space for the suffix and first token, and indices of
whole joined batches in the same view's `transfers` list. A cut needing only
one block of a batch still waits for that batch's full delivery. On a stale
report, admission checks the same cut against the same menu on fresh state;
it does not pick a replacement. The primary `reproduce` and `check-followup`
commands still use the original `Longest` menu.

`RouterView` also exposes each worker's scheduler state at the observation tick
(the sample time for a delayed report). Ready prompts are oldest first; the
decode queue is in rotating batch order with each response's current context.
Pending jobs are in admission order and refer to the whole observed batches
they still need. A scheduled dispatch has not picked a phase yet: receipts and
tied arrivals can change what it will run. A running phase records its start
and fixed prefill chunk or decode batch shape. Its remaining service is the
profile cost for that shape minus elapsed simulated time, not a scheduled
completion from the event heap. The snapshot contains no recorded output
lengths or future work. Serial scoring still uses the same completed-output
history and full backlog estimate.

`RouterView::forecast_actions` can project each placement with
`ComputeForecast::SchedulerAware` instead. Starting from that same snapshot,
it accounts for a running phase's residual, then alternates bounded prefill
chunks and rotating decode batches only until the proposed first token. Both
compute forecasts use the same completed-output mean for unknown lengths. On
an idle worker, pending jobs wake it at their forecast receipt times. During
compute, earlier receipts join the queues without changing the running phase;
receipts tied with completion are applied after the work and before dispatch.
Tied receipts use batch start order then waiter admission order. Readiness is
estimated from whole batches, so ordering within a physical batch can differ
from the replay's per-block publication. The aware link estimate includes any
new batch the proposed placement would start when forecasting the jobs already
waiting. The nominal estimate charges only that job's required batches.

The serializable decision records `projected_phases` and `fell_back_to_serial`.
If any candidate needs a phase beyond the shared 4,096-phase budget, **all**
placements are scored again using serial compute with the same menu, link
forecast and ties. A run's fallback fraction counts flagged arrivals over
arrivals scored with scheduler-aware compute. The new forecast does not change
execution, predict future capacity failures or see future arrivals. The locked
tests compare the two predictors on the same forced placements, including a
receipt during a running decode and a receipt tied with completion. Calibration
on traces and aggregate fallback rates are follow-up measurements, not part of
`reproduce` or `check-followup`.

## Frozen trace protocol (before comparing policies)

`experiments/paper.toml` fixes the inputs for the paired comparisons. The
controlled map’s synthetic costs are not trace measurements. No trace pilot was used to set targets. For an
interactive paper assistant, allow one second to start and require at least
10 tokens/s thereafter (mean gap ≤100 ms). These are design goals, not a
claim about user preferences. At a given trace and load, call tracking the
link worthwhile if pooled aware minus nominal goodput is at least 0.1 on-time
requests/s: at least one extra successful interaction per ten seconds on the
same hardware. Pool by summed on-time counts over summed measurement seconds;
also show every paired window difference, including ties and losses.

Use the qualified positive-length 8,192-context subset and selected A100
profile. Start each window independently from empty state, with 30 source
seconds of preceding warm-up, then 60 measured seconds, then 30 seconds of
follow-up and drain. Use the same original line IDs, source timestamps and
tie order for every policy. Divide all times relative to warm-up start,
including window boundaries, by the offered-load multiplier; use the scaled
measurement duration for goodput. The first three spaced windows are fixed by
source time, not selected for overlap or outcomes. No sampling or RNG seeds.

## Paired workload results

Open `target/paper/{conversation,toolagent}-goodput.svg`. Each panel uses the
same axes within a workload: offered arrivals/s and on-time arrivals/s, both
pooled by measurement duration. `pooled.csv` holds the plotted points.
`windows.csv` gives per-window diagnostics; `deltas.csv` subtracts policy
goodputs **within** each window. The companion `{trace}-{load}-{start}-{policy}.csv`
ledgers include warm-up and follow-up. Times are relative to warm-up start in
replay ns; `window_start_ms` in summary files is the unscaled source time.
Run `python3 experiments/check_comparison.py` (3.11+) after reproduction to
check arrival IDs/times against both source files and reconcile the figures’
input data and differences against all 96 ledgers.

**Aware minus nominal was zero on all 24 paired windows.** Enabling transfer
itself had a different effect: these are nominal minus local goodputs, in
requests/s, for the three windows in source order (rounded to three decimals).

| Load | Conversation | Tool/agent |
|---:|---|---|
| 0.5× | 0, +0.033, +0.008 | 0, +0.017, +0.017 |
| 1× | 0, +0.133, 0 | −0.017, −0.017, +0.083 |
| 2× | −0.033, −0.033, 0 | 0, 0, 0 |
| 4× | 0, 0, 0 | 0, 0, 0 |

`contested_opportunity` is evaluated before choosing: at least one feasible
remote plan would receive bytes while an active physical batch **not joined by
that plan** is using the link. Count the arrival once, whether it waits, copies,
recomputes or is rejected. Among all measured nominal arrivals, conversation
had 0/274 at each load; tool/agent had 1/845 (0.12%) at each of 0.5× and 1×,
then 0/845 at each higher load. At 0.5× the opportunity was request 1514,
which waited rather than transferring. These are repeated cohorts under
different loads, not independent samples. At the highest load all policies on
both workloads missed every measured arrival’s combined target: equal goodput
does not imply equal latency. The comparison ran on one i5-12500H under WSL2
using the published profile, without a GPU.

The [boundary report](experiments/boundary.md) compares these results with unique
prefixes, ample bandwidth and stale telemetry, and derives the crossover's
sensitivity to A100 compute costs.

## Two copies at the same tick, but no routing flip

Open `target/paper/burst-nominal.svg`. This is a post-selected tool/agent
burst (1×, window starting at source 120 s), not an estimate of how common
contention is. Time zero on the plot is replay 89.999 s. Compare the same
IDs on `burst-{shortest,local,aware}.svg`; simultaneous marks can coincide.

Each released workload has 1,180 distinct timestamp ticks spaced 2,997–3,003
ms apart. We preserve tied arrivals in file order. This is a burst in the
released replay, not evidence of sub-millisecond production co-arrival.
1061 and 1076 arrive at the same tick, in that order. Nominal sends two
64 MiB blocks to B for 1061. For 1076, A already holds 6,144 of its 7,173
prompt tokens; B has 7,168. Sending the two missing blocks to A leaves five
tokens of prefill. Both predictions see 128 MiB headed to B. Nominal says
the blocks for A will be ready in 10 ms; aware says 20 ms. Both pairs of
blocks actually arrive at +20 ms. **The queue hides the extra 10 ms**:
A's estimated backlog is 20.749 s. On this one snapshot the predicted TTFT
is 20.774 s for transfer, 20.925 s for recomputing the suffix on A and
21.572 s for waiting on B. Both choose transfer. Actual TTFT is 4.466 s:
the backlog estimate is not a reservation on the scheduler.

| ID | Shortest queue | Local cache-aware | Nominal = aware |
|---|---|---|---|
| 935 (already decoding) | wait A, 482 / 34 | wait B, 484 / 29 | copy A, 990 / 30 |
| 1061 | wait B, 3574 / 34 | recompute A, 3697 / 25 | copy B, 2194 / 27 |
| 1076 | wait A, 2675 / 79 | wait B, 2781 / 65 | copy A, 4466 / 29 |

Cells give actual TTFT / mean TPOT in ms, rounded. 935 meets both targets
under all four policies; 1061 and 1076 miss TTFT but meet TPOT everywhere.
On A in the nominal run, 935 emits at +21.0 and +82.1 ms. Two 128-token
prefill chunks for 1039 finish between those emissions: the token gap includes
other prompts' compute, not just decode. The local-only and shortest-queue
runs already have different cache contents and queues before 1076; their
latencies are **not** the isolated effect of changing a forecast.

For each policy, `burst-*-scores.csv` scores all feasible three-action
candidates twice before each tied arrival is placed. Winner means best under
that forecast, not the executed baseline decision. Backlog, block readiness
and TTFT are predicted durations from arrival in ns; prefix_blocks is the
total prefix after a transfer, not newly sent blocks. `burst-*-events.csv`
records actual clock times (ns) from −500 to +5,000 ms around the burst:
one row per arrival, received block, finished prefill chunk (quantity in
tokens), token emitted or capacity failure. Join by original line ID to
the ordinary ledger for outcomes outside the crop.

To compare placements without changing earlier decisions, follow the
[1076 decision card](experiments/inspect-1076.md). Its `inspect` command reruns
the nominal window from the same warm-up and forces a different legal placement
at just one arrival. It emits replay-backed branch data separate from the
primary runs, including the extra one-block copy to A.

All 24 paired nominal and aware ledgers are identical, including actions,
workers and token endpoints, not merely goodput. Neither contested arrival
(1514 at 0.5×, 1076 here) changed the choice. The 70→130 ms estimate that
*does* flip transfer to recompute is the synthetic crossover, not a measured
trace gain.

## Counting on-time arrivals

`ledger::Ledger::run` drains the full supplied arrival stream. Give each policy
identical inputs (including warm-up and follow-up); do not stop at the window
end. `write_csv` records one row per original line ID, in source order. Times
are absolute replay-clock nanoseconds. Empty worker/action means no placement;
`action` records the router's accepted choice, not how many local tokens it
actually reused under stale reports. Delaying queue, cache and link observations
together cannot establish a link-only effect. Empty token timestamps mean no
token emitted. One token has equal first and
last times. Decode-capacity failures retain their partial output. Unexpected
simulator errors abort the run rather than producing a partial result.

`summarize(start_ns..end_ns, ttft_target_ns, tpot_target_ns)` selects arrivals
in the half-open window, regardless of departure. TTFT is first minus arrival;
no first token is a TTFT miss. TPOT is (last minus first) / (emitted minus one)
when there is at least one gap; otherwise it is not scored. Target equality
passes. Only completed responses passing both applicable targets count toward
goodput (count / window seconds) and on-time fraction (count / offered arrivals).
Incomplete, TTFT-miss and observed TPOT-miss counts may overlap. Nearest-rank
p95 TTFT uses only arrivals emitting a token, including partial responses;
no samples means no percentile. An empty cohort has zero goodput and no
on-time fraction. Action counts, including `none`, sum to offered arrivals;
divide by offered for shares. Delivered bytes count physical link traffic
for the **whole drained run**, not bytes attributed to cohort members: one
copy can serve multiple arrivals on opposite sides of a window boundary.

## Local router baselines

At arrival, `Replay::router_view` snapshots both workers' complete resident
prefixes, local admission feasibility, assigned jobs (including copy waiters),
and active physical copies with remaining bytes rounded up. The local policies
ignore the link. Shortest queue minimizes assigned request count; the
[Preble-inspired](https://proceedings.iclr.cc/paper_files/paper/2025/hash/5bc342f48de8264779952fac378f96dc-Abstract-Conference.html) rule minimizes
predicted backlog + uncached chunk times + one decode step. Both skip infeasible
workers, break ties toward A and reuse the chosen worker's local prefix.

Backlog is an approximation, not a forward run of the scheduler. Charge each
assigned job its uncompleted prefill chunks and estimated remaining tokens at
the single-response decode cost for its current (or post-prefill) context.
Estimate total output as the rounded-up mean emitted by successfully finished
responses across both workers, initially one. Subtract tokens already emitted,
leaving at least one for an unfinished job, bounded by the context limit.
This serial-work proxy ignores batching, copy delays and fractional progress
inside a phase: a long response can make a worker look busier than it is.
Neither scoring nor history estimation reads recorded output lengths.

## Wait, transfer, or recompute

A local placement is **wait** on a worker tied for the longest nonempty
resident match, **recompute** otherwise (still reusing whatever is local).
The transfer alternative acquires the longest contiguous prefix available
from the two caches and joinable batches. It must extend the local match
and fit the destination KV budget, including new reservations. This rule
does not search shorter partial-copy lengths.

Both forecasts score `max(predicted backlog, predicted blocks-ready delay)
+ remaining prefill + first decode`. Nominal divides required physical work
by idle bandwidth: new bytes plus the remaining bytes of each joined batch
once. Aware also accounts for independent batches, assuming no later starts.
If the largest required batch has M bytes left, every active batch with r
bytes left receives min(M,r) bytes before that last required finish. Include
the proposed new batch in this sum. Both policies join and execute on the
same physical link. Equal TTFT favors no new copy, then the lower worker ID.

`cargo test --locked measured_hand_crossover` forces each action rather than
treating its score as an outcome. The 6,144-token prefix occupies 768 MiB
(K and V × 32 layers × 8 KV heads × 128 elements × 2 bytes per element).
At 12.5 GiB/s a second equal-sized copy changes the transfer's measured TTFT
from 70 to 130 ms; waiting and recomputing remain at 110 and 100 ms. These
are controlled service costs, not measurements of A100 performance.

## Worker rounds

Both workers use the same nonpreemptive scheduler. At each clock tick the
replay applies completions and block deliveries, handles tied arrivals in
file order, then dispatches idle workers. A round decodes one token each for
up to eight responses, then prefills up to 128 tokens for the oldest ready
prompt. An empty phase costs nothing. An unfinished prompt stays at the
head; responses rotate to the tail after their batch. Admission order is
when work becomes ready, not the original arrival time. A fully cached
prompt joins the response queue directly.

In this model prefill **only** builds prompt KV. Even the first output token
costs one decode step. At decode completion every member emits simultaneously,
adds one logical token to its processed context, and leaves if its execution-side
output count is exhausted. Profile padding never adds logical tokens. The
single-worker clock tests (`cargo test --locked --test clock`) check elapsed
phase times against the [independent predictor checks](profiles/README.md)
and show a response's token gap lengthening by an intervening prefill chunk.
The tests warm the cache with scheduled block deliveries, not a supplied hit count.

## Finite worker KV

Each worker gets its own byte budget (48 GiB in the selected profile), rounded
down to whole 131,072-byte token slots. At admission, scan complete blocks in
order until the first miss; a key includes all preceding hashes. Pin the hits
and reserve private slots for the uncached prompt (including its partial tail)
and one output token. A failed admission changes no cache state. A prefill
completion publishes each newly finished full block, merging identical KV if
another job or delivery already published it. Partial blocks and output KV
stay private. A scheduled incoming block holds 512 slots but is not a hit until
delivery. `Replay::transfer` admits the private suffix and first output slot
before starting a copy. All newly needed remote blocks for that placement
travel as one batch and become available together. An overlapping request
joins by (destination, full block path); only its additional missing blocks
start another batch. Source blocks stay pinned through delivery; each waiter
then holds destination pins until its own job releases them. Jobs enter the
ready queue only when all required batches have arrived.

Both directions share one configured bytes/second rate equally per active
batch, independently of worker compute. The clock recomputes the next finish
on active-set changes, publishes deliveries before tied arrivals, and counts
payload bytes once per completed batch. Service is accounted in billionths
of a byte (discarding less than one such unit per active batch per update);
completion rounds up to a nanosecond. `receive_after` is a synthetic fixture
for seeding controlled states; it does not contribute link traffic.

After a decode batch emits, release finished jobs first. In batch order, each
survivor reserves one more slot. If it cannot, report a decode capacity failure
at that tick and release its pins and private slots; already emitted tokens
still count. No job reserves its recorded future output length. For space,
evict unpinned resident blocks by oldest last use (pin, publication or release),
then lexicographic hash path on a tied tick. Eviction need not preserve parents:
a resident descendant past a gap is not a prefix hit.

## FAST ’25 workload audit

```sh
cargo run --locked -- audit --config experiments/paper.toml
```

This verifies SHA-256 over the original JSONL bytes before parsing each file.
Missing or changed inputs fail the audit; restore them from Git or from the
pinned [release directory](https://github.com/kvcache-ai/Mooncake/tree/df19e4eeb8bf49836f3612d8eb7b5b76fa757ee2/FAST25-release/traces)
and rerun. Both full releases fit in ordinary Git (3,029,533 and 4,415,857
bytes respectively). `data/mooncake/` contains the unmodified conversation
and tool/agent files from Mooncake and its [Apache 2.0 license](data/mooncake/LICENSE-APACHE);
the pinned release has no separate trace license or NOTICE. Provenance and
digests are in [`experiments/paper.toml`](experiments/paper.toml).

| Workload | Requests | Min | p50 | p95 | Max | Above 8,192 | Share |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Conversation | 12,031 | 895 | 7,255 | 40,056 | 126,527 | 5,570 | 46.30% |
| Tool/agent | 23,608 | 895 | 6,403 | 26,446 | 126,527 | 5,282 | 22.37% |

Lengths are **input plus output** tokens, with nearest-rank percentiles over
all arrivals in each file. Many requests exceed the original Llama 3 8B
context limit. The audit also verifies the selected profile and prints the
request and prefix-token counts for the fixed replay subset.
The loader keeps the one-based JSONL line as the request ID within its trace,
preserves relative millisecond timestamps and does not reorder ties. Invalid
records (including blank lines) or decreasing timestamps fail rather than
being skipped. Both releases satisfy the guide example’s hash-count rule:
one hash per 512-token block, including a final partial block if present.

Development checks (rustup selects the pinned compiler and components):

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
