# KV Crossover Simulator Architecture

> **Reference Scope (Event-Clock Simulator, Forecasting Policies, and Trace Audit):**
> - `kv-crossover` is a deterministic, laptop-reproducible discrete-event simulator of KV-prefix routing across two identical single-A100 workers connected by one shared bidirectional KV link.
> - **Forecasts vs. observed outcomes:** Router scores (`predicted_*_ns`) are snapshot approximations computed at arrival; ledger and event-log timestamps are observed simulated event-clock outcomes. Neither routing nor history estimation ever reads recorded output lengths or future events.
> - **Logical joins vs. physical bytes:** Multiple overlapping requests can logically join the same in-flight transfer batch; physical link traffic is counted once per completed physical batch.
> - **Synthetic fixtures vs. A100 trace evidence:** Hand-constructed timing tables (`measured_hand_crossover`, `prefix-oracle`) and forced-placement checks validate executor mechanics; paired trace claims use the verified Vidur A100 profile on the qualified `<= 8,192`-token Mooncake FAST '25 subset.

Related documents: [README](README.md), [A100 profile guide](profiles/README.md), [hardware qualification](profiles/qualification.md), [primary results](experiments/primary-results.md), [release rehearsal guide](experiments/rehearsal.md), and [interactive demo guide](demo/README.md).

---

## System Overview

![KV-prefix routing conceptual architecture overview](experiments/figures/kv-routing-overview.svg)

*Conceptual architecture diagram above (not an audited replay trace): each arriving prompt exposes a prefix of full 512-token blocks and an uncached suffix; the router evaluates waiting on a warm worker, recomputing on a colder worker, or transferring a contiguous block prefix over the shared KV link.*

The conceptual dataflow below traces one deterministic request from the arrival stream through prefix matching, snapshot scoring, event-clock execution, and ledger reporting:

```mermaid
flowchart LR
    A["Arrival (Event Clock)"] --> B["Prefix Matcher (512-Token Blocks)"]
    B --> C["RouterView Snapshot (No Future Peek)"]
    C --> D["Policy Scorer (Menu, Compute, Link)"]
    D --> E["Admission & Event Clock (2 Workers + Shared Link)"]
    E --> F["Ledger & Audit (CSV / JSON)"]
```

*Conceptual model diagram of the deterministic simulator pipeline.*

### Core Module Map

| Module | Responsibility |
| --- | --- |
| [`src/kv.rs`](src/kv.rs) | Path-dependent `BlockId`, 512-token block byte accounting, finite per-worker KV cache, pinning, and LRU/lexicographic eviction |
| [`src/link.rs`](src/link.rs) | Equal-sharing bidirectional KV link, sub-byte service accounting, and physical batch completion clock |
| [`src/profile.rs`](src/profile.rs) | Verified Vidur A100 table loader, prefill tail charging, decode mean-bucket lookup, and synthetic hand profiles |
| [`src/replay.rs`](src/replay.rs) | Two-worker nonpreemptive event-clock scheduler (`Replay`), tick ordering, batch joining, and `RouterView` snapshots |
| [`src/router.rs`](src/router.rs) | `RouterView`, `CopyMenu` (`Longest` / `Budgeted`), local baselines, serial compute scoring, nominal/aware link forecasts, and deterministic tie-breaking |
| [`src/router/scheduler.rs`](src/router/scheduler.rs) | Bounded forward first-token projection (`ComputeForecast::SchedulerAware`) with shared 4,096-phase fallback cap |
| [`src/ledger.rs`](src/ledger.rs) | Full-stream draining (`Ledger::run`), per-ID CSV emission (`write_csv`), and windowed cohort target summaries (`summarize`) |
| [`src/workload.rs`](src/workload.rs) / [`src/audit.rs`](src/audit.rs) | Strict Mooncake FAST '25 JSONL loader, SHA-256 verification, and full-vs-qualified prefix-reuse audit |

---

## 1. Prefix Matching and Block Identity

Prefix reuse operates strictly on full **512-token blocks** (`BLOCK_TOKENS = 512`). For Llama 3 8B in BF16/FP16 (`K` and `V`, 32 layers, 8 KV heads, head dimension 128, 2 bytes per element):

```text
bytes_per_token = 2 * 32 * 8 * 128 * 2 = 131,072 bytes/token
bytes_per_block = 512 * 131,072        = 67,108,864 bytes (64 MiB)
12-block prefix = 6,144 tokens         = 805,306,368 bytes (768 MiB)
```

Matching rules:

- **Ordered, path-dependent identity (`BlockId`):** The matcher compares block hashes in order from block 0 until the first difference. A block's cache key includes the full sequence of all preceding block hashes, so identical local hashes under diverging prefixes never match.
- **Full blocks only:** Only complete 512-token blocks from both prompts qualify for prefix reuse. A partial trailing block is never shared and always requires local prefill.
- **Distinct from attention kernel blocks:** Vidur's 16-token attention kernel block is an internal execution unit, not the trace's 512-token unit of prefix reuse.

### Smoke Check on the Mooncake Pair Fixture

[`examples/mooncake-pair.jsonl`](examples/mooncake-pair.jsonl) serializes the two-request example from the [Mooncake FAST '25 trace guide](https://github.com/kvcache-ai/Mooncake/blob/df19e4eeb8bf49836f3612d8eb7b5b76fa757ee2/FAST25-release/README.md) (one request per line; not a workload replay). From the repository root with [rustup](https://rustup.rs/) installed:

```sh
cargo run --locked -- prefix examples/mooncake-pair.jsonl
# reusable_tokens=6144 local_tokens=328
```

Twelve full 512-token blocks (`6,144` tokens) match in order; the remaining `328` tokens of the arriving prompt's `6,472` tokens require local processing.

---

## 2. Finite Worker KV Cache and Eviction

Each worker manages an independent finite KV cache (`src/kv.rs`). In the selected A100 profile ([`experiments/paper.toml`](experiments/paper.toml)), each worker has a **48 GiB** (`51,539,607,552` bytes) KV budget, rounded down to whole `131,072`-byte token slots (**393,216 token slots** per worker).

### Admission, Publication, and Private Reservations

1. **Admission scan:** On local admission, the worker scans complete 512-token blocks in order until the first cache miss (with each key carrying its full preceding hash path).
2. **Pinning and private slots:** The worker pins all matched resident prefix blocks and reserves private slots for the uncached prompt suffix (including any partial tail) plus **one** output token slot.
3. **Atomic failure:** A failed admission mutates no cache state (no pins are incremented, no private slots are reserved, and no blocks are evicted).
4. **Block publication:** When a prefill chunk finishes, each newly completed full 512-token block is published to the worker's shared resident cache. If another job or transfer delivery already published that exact path-dependent block, the cache merges the identical KV instead of duplicating it.
5. **Private state and in-flight reservations:** Partial prompt blocks and generated output KV always remain private to their owning job. An incoming scheduled transfer block holds `512` destination token slots while in flight, but does not become a reusable prefix hit until delivery completes.

### Decode Capacity Check

After a decode batch emits tokens at a clock tick:

1. **Release finished jobs first:** Any job whose execution-side output count is now exhausted releases its prefix pins and private slots immediately.
2. **Reserve next-token slots in batch order:** Each surviving job in the batch attempts to reserve **1** additional private slot for its next output token.
3. **Decode capacity failure:** If a survivor cannot obtain that slot (even after evicting eligible unpinned resident blocks), the simulator reports `decode_capacity_failure` at that tick and releases all of that job's pins and private slots. Already-emitted tokens remain recorded in the ledger.
4. **No future output reservation:** No job ever reserves its recorded future output length upfront.

### Eviction Order

When space is needed for reservations or publications, the cache evicts unpinned resident blocks ordered by:

1. **Oldest last-use timestamp** (updated whenever a block is pinned, published, or released).
2. **Lexicographic hash path (`BlockId`)** on a tied timestamp.

Eviction is **not** required to preserve parent blocks. A resident descendant past an evicted ancestor gap is never treated as a prefix hit, because prefix matching always stops at the first missing block.

---

## 3. Nonpreemptive Worker Scheduler Rounds

Both workers (`Worker A` and `Worker B`) run the same nonpreemptive, event-clock scheduler (`Replay` in [`src/replay.rs`](src/replay.rs)). All simulated durations live strictly on the event clock, never wall-clock time.

### Tick Ordering

At every event-clock timestamp, the replay advances in a fixed three-step order:

1. **Completions and deliveries:** Apply finishing compute phases and completing transfer batches (publishing delivered blocks into destination caches).
2. **Arrivals:** Process requests arriving at that timestamp in original file order (preserving tied arrivals without reordering).
3. **Dispatch:** Dispatch idle workers that now have ready work.

### Round Structure

A busy worker alternates between a decode phase and a prefill phase without preemption:

- **Decode phase:** Decode **1 token** each for up to **8** ready responses, taking them from the front of the decode queue in rotating batch order.
- **Prefill phase:** Prefill up to **128** prompt tokens for the oldest ready prompt at the head of the prefill queue.
- **Zero-cost empty phases:** If one queue is empty, its phase costs `0 ns` and the worker checks the other queue immediately.
- **Queue discipline:** An unfinished prompt stays at the head of the prefill queue until its entire prompt is processed. Decoding responses rotate to the tail of the decode queue after their batch completes. Admission order into the ready queues is determined by when work becomes ready (arrival time for local placements, final required batch delivery for transfers), not original arrival time. A fully cached prompt skips prefill and joins the decode queue directly.

### Prefill, Decode, and Padding Semantics

- **Prefill builds prompt KV only:** Even the very first output token requires one decode step after prefill finishes.
- **Simultaneous batch emission:** At decode phase completion, every member of the batch emits its token at the exact same tick, increments its processed logical context by 1 token, and exits if its execution-side output count is exhausted.
- **Timing padding never alters logical state:** Charging short prefill tails to a wider profile bucket (see [`profiles/qualification.md`](profiles/qualification.md)) affects only phase duration, never logical token progress or KV slot counts.

### Clock Verification

Run the single-worker clock test suite to verify phase durations against the [independent Vidur predictor checks](profiles/README.md) and confirm that an intervening prefill chunk widens a decoding response's inter-token gap:

```sh
cargo test --locked --test clock
```

These tests warm caches using scheduled block deliveries rather than injected hit counts.

---

## 4. Shared Bidirectional KV Link and Batch Joining

Both transfer directions (`A -> B` and `B -> A`) share a single configured link bandwidth (**12.5 GiB/s** = `13,421,772,800` bytes/s in [`experiments/paper.toml`](experiments/paper.toml)), divided equally across all currently active physical batches and operating independently of worker GPU compute ([`src/link.rs`](src/link.rs)).

### Transfer Admission and Batch Joining (`Replay::transfer`)

- **Destination reservation first:** Before initiating any copy, `Replay::transfer` admits the destination's private slots for the uncached suffix and first output token (along with destination reservations for newly incoming blocks).
- **Single batch per placement's new blocks:** All newly needed remote blocks for a placement travel together as one physical batch and become available together upon batch completion.
- **Logical joining by `(destination, full block path)`:** An overlapping request targeting the same destination joins any in-flight batches that already carry blocks in its required prefix. It starts a new physical batch only for additional missing blocks not already resident or in flight to that destination.
- **Pin lifetime:** Source blocks remain pinned on the source worker until batch delivery completes; upon delivery, each waiter holds destination pins on those blocks until its own job releases them.
- **Ready-queue entry:** Waiters enter the destination's ready queue only when **all** of their required batches have arrived.

### Sub-Byte Precision and Physical Traffic Accounting

- Whenever the active batch set changes (a batch starts or finishes), the link clock advances accumulated service and recomputes the next completion tick.
- Service is accounted in **billionths of a byte** (`10^-9` byte units), discarding any fractional remainder smaller than `1` unit per active batch per update. Batch completion timestamps round **up** to the next whole nanosecond.
- Completing deliveries at a tick are published before tied arrivals at that tick.
- **Physical vs. logical accounting:** Payload bytes are counted **once per completed physical batch**. Multiple requests joining one batch share its delivery without multiplying physical link bytes.
- **Synthetic cache seeding:** `Replay::receive_after` seeds controlled cache states in tests and hand fixtures without adding physical link traffic.

---

## 5. Router Views, Menus, and Forecasting Models

At each arrival (or at the delayed sample tick under stale telemetry), `Replay::router_view` builds an immutable `RouterView` snapshot (`src/router.rs`).

### What `RouterView` Sees (and Never Sees)

Each snapshot captures:

- Both workers' complete resident prefixes and local admission feasibility (`can_admit_local`).
- Each worker's `ScheduleView`:
  - `prefill`: ready prompts in oldest-first order (including any currently running chunk).
  - `decode`: active responses in rotating batch order with each response's current processed context (running batch at front).
  - `pending`: transfer waiters in admission order, referencing indices of the whole observed batches they still need.
  - `activity`: `Idle`, `DispatchScheduled` (the scheduler has not picked a phase yet because block deliveries and tied arrivals at the tick can still change what runs), or `Running(DispatchedPhase)` (records start tick and fixed prefill chunk or decode batch shape).
  - `turn`: preferred next phase (`Decode` or `Prefill`).
- Active physical batches in `RouterView::transfers`, with remaining bytes rounded up.
- Running-phase residual service: computed strictly as `profile_cost(shape) - elapsed_simulated_time` (never peeking at the simulator's event heap).
- **Zero oracle leakage:** `RouterView` contains no recorded output lengths and no future arrivals or events.

### Policy Matrix Dimensions

Routing policies are composed from four orthogonal dimensions:

| Dimension | Variants | Mechanism |
| --- | --- | --- |
| **Local Baselines** (`LocalPolicy`, link ignored) | `shortest` (`ShortestQueue`) | Minimizes assigned request count (`queued_and_active`, including pending waiters); skips infeasible workers; breaks ties toward Worker A; reuses chosen worker's local prefix. |
| | `local` (`CacheAware`) | [Preble-inspired](https://proceedings.iclr.cc/paper_files/paper/2025/hash/5bc342f48de8264779952fac378f96dc-Abstract-Conference.html) serial rule minimizing `predicted_backlog + uncached_prefill + first_decode`; skips infeasible workers; breaks ties toward Worker A; reuses chosen worker's local prefix. |
| **Copy Menu** (`CopyMenu`) | `Longest` | Offers each feasible local action (`wait` on a worker tied for the longest nonempty resident match, `recompute` otherwise) plus at most one transfer per destination acquiring the longest contiguous feasible remote extension (from resident caches and joinable batches) that fits destination KV budget. Used by `reproduce` and `check-followup`. |
| | `Budgeted` | Offers the same local actions plus **every** feasible total cut at full 512-token block boundaries beyond the destination's resident prefix, in increasing order, stopping at the first block that is neither resident, joinable, nor available at the source. |
| **Compute Forecast** (`ComputeForecast`) | `Serial` | Sums uncompleted prefill chunks plus estimated remaining single-response decode steps for every assigned job; scores candidates as `max(backlog, blocks_ready) + suffix_prefill + first_decode`. |
| | `SchedulerAware` | Forward bounded projection (`RouterView::forecast_actions`) from the snapshot accounting for running-phase residual, bounded 128-token prefill chunks, and rotating 8-wide decode batches until the proposed first token, subject to a shared `4,096`-phase cap. |
| **Link Forecast** (`CopyForecast`) | `Nominal` | Divides only the candidate's required physical work (new bytes plus remaining bytes of each unique joined batch) by idle link bandwidth. |
| | `ContentionAware` (`aware`) | Equal-sharing finish time over all currently active physical batches plus the proposed new batch (assuming no later starts). |

### Copy Menu Details and Stale-Report Revalidation

- Each `CopyPlan` records the total target `prefix_blocks` (including resident blocks), `resident_blocks` to pin, private `suffix_and_first_token_slots`, `new_bytes` of newly transmitted blocks, and distinct `joined_batches` indices into `RouterView::transfers`.
- **Whole-batch dependency:** A cut that needs even a single block of an in-flight batch must still wait for that entire batch's delivery.
- **No silent rerouting under stale reports:** When telemetry is delayed, admission revalidates the chosen `(worker, action)` against the **same menu** on fresh simulator state (`RouterView::offers`); if that cut is no longer offered, the request is rejected rather than silently rerouted to a replacement cut.

### Compute Forecast Details

**Serial compute (`ComputeForecast::Serial`):**

- Estimates each unfinished job's total output length using the rounded-up global mean output tokens emitted by successfully completed responses across both workers (initially `1`), never reading recorded output lengths.
- Subtracts tokens already emitted, leaving at least `1` remaining token for any unfinished job, bounded by remaining context (`8,192 - max(processed_tokens, input_tokens)`).
- Charges each assigned job (prefill, decode, and pending) its remaining 128-token prefill chunks plus its estimated remaining output tokens at the single-response decode cost for `max(processed_tokens, input_tokens)`.
- This unbatched serial-work proxy ignores decode batching, copy delays, and fractional progress inside an active phase; a long response can make a worker appear busier than it actually is.

**Scheduler-aware compute (`ComputeForecast::SchedulerAware` via `RouterView::forecast_actions`):**

- Starts from the exact same `RouterView` snapshot and completed-output mean.
- Subtracts elapsed simulated time from any currently running phase's profile cost (`DispatchedPhase::remaining_ns`), then alternates bounded 128-token prefill chunks and rotating up-to-8-wide decode batches only until the proposed arrival emits its first token.
- On an idle worker, pending jobs wake the worker at their forecast receipt times. During a running compute phase, earlier receipts join the queues without altering the running phase; receipts tied with phase completion are applied after the work finishes and before the next dispatch, in batch start order and then waiter admission order.
- Because readiness is estimated from whole observed batches, ordering within a multi-block physical batch can differ from the replay's per-block publication.
- When forecasting already-waiting jobs, `ContentionAware` includes any new physical batch that the proposed placement itself would start; `Nominal` charges each waiting job only its own required batches.
- **Shared 4,096-phase budget (`PROJECTED_PHASE_CAP`):** Across all attempted candidate placements for one arrival (including in-progress residuals), if any candidate needs a phase beyond `4,096`, **all** placements for that arrival are re-scored using `ComputeForecast::Serial` with the same menu, link forecast, and tie-breaking rules. The serializable `DecisionForecast` records `projected_phases` and `fell_back_to_serial`. A run's fallback fraction counts flagged arrivals divided by arrivals scored with scheduler-aware compute.
- Scheduler-aware forecasting does not change execution mechanics, predict future decode capacity failures, or see future arrivals.

### Link Forecast Equations and Contention Diagnostic

Let $B$ be the configured link bandwidth (`link_rate`, in bytes/s), $N$ be the candidate's `new_bytes` (in bytes), and $J$ be the set of distinct indices in `joined_batches` with observed remaining bytes $r_j$. Predicted readiness is rounded up to whole nanoseconds (`10^9` ns/s):

- **Nominal (`CopyForecast::Nominal`):**
  $$\text{ready}_{\text{nominal}} = \left\lceil \frac{\left(N + \sum_{j \in J} r_j\right) \cdot 10^9}{B} \right\rceil \text{ ns}$$
- **Contention-aware (`CopyForecast::ContentionAware`):** Let $M = \max\left(N,\; \max_{j \in J} r_j\right)$ be the largest remaining byte count among the candidate's required batches (proposed new batch plus joined batches), and let $A$ be the set of all currently active physical batches on the link plus the proposed new batch (if $N > 0$). Under equal sharing with no later arrivals, every batch $i \in A$ with remaining bytes $r_i$ receives $\min(M, r_i)$ bytes before the last required batch finishes:
  $$\text{ready}_{\text{aware}} = \left\lceil \frac{\left(\sum_{i \in A} \min(M, r_i)\right) \cdot 10^9}{B} \right\rceil \text{ ns}$$
- **Pre-decision `contested_opportunity`:** Evaluated before choosing a placement. True if at least one feasible remote copy plan would receive bytes while an active physical batch **not joined by that plan** is currently on the link. Each arrival is counted once regardless of whether it waits, copies, recomputes, or is rejected.

### Deterministic Tie-Breaking Order

All copy-capable scorers rank candidate placements by the following lexicographic tuple (`rank` in [`src/router.rs`](src/router.rs)):

1. Lowest `predicted_ttft_ns`
2. No new physical batch (`new_copy_bytes == 0` preferred over `> 0`)
3. Lower worker ID (`Worker A` before `Worker B`)
4. Fewer `new_copy_bytes`
5. Local action (`Wait` or `Recompute`) before `Transfer`
6. Smaller `total_prefix_blocks` cut

Expanding the copy menu (for example, from `Longest` to `Budgeted`) cannot increase the minimum **predicted** TTFT on the same snapshot under the same scoring model, because `Budgeted` contains every candidate in `Longest` (under `SchedulerAware` projection, a wider menu can still exhaust the shared 4,096-phase cap and trigger a fallback to serial scoring for that arrival). That monotonicity applies only to the snapshot prediction; it does not guarantee better measured latency or higher goodput on a dynamic replay.

---

## 6. Ledger Accounting, Target Definitions, and Verification Fixtures

### Draining and Per-Request CSV (`ledger::Ledger`)

- `Ledger::run` drains the **entire** supplied arrival stream (warm-up, measured window, and follow-up) rather than truncating at window end. Every compared policy receives identical input streams.
- `write_csv` emits one row per original one-based line ID in source order, with all timestamps in absolute replay-clock nanoseconds.
- Empty worker and action fields denote rejection (`OutcomeStatus::Rejected`). `action` records the router's accepted decision, not how many local tokens were ultimately reused under stale reports (delaying queue, cache, and link observations together cannot isolate a link-only effect).
- Empty token timestamps mean zero tokens were emitted. A single-token response has equal first and last token timestamps.
- A request encountering `decode_capacity_failure` retains its partial output and token timestamps.
- Unexpected simulator errors abort the run rather than producing partial outputs.

### Windowed Cohort Summary (`Ledger::summarize`)

`summarize(start_ns..end_ns, ttft_target_ns, tpot_target_ns)` evaluates arrivals whose arrival timestamp falls in the **half-open** window `[start_ns, end_ns)`, regardless of when they finish:

| Metric | Definition | Protocol Target / Rule |
| --- | --- | --- |
| **TTFT** | `first_token_ns - arrival_ns` | `<= 1,000 ms` (`experiments/paper.toml`); no first token is a TTFT miss |
| **TPOT** | `(last_token_ns - first_token_ns) / (emitted - 1)` for `emitted >= 2` | `<= 100 ms` (`>= 10 tokens/s`); single-token responses are unscored for TPOT |
| **Target pass** | Equality passes (`<=`) | Only **completed** responses meeting all applicable targets count as on-time |
| **Goodput** | `on_time_completed / window_seconds` | Uses scaled window duration when load multipliers apply |
| **On-time fraction** | `on_time_completed / offered_arrivals` | Empty cohort has `0` goodput and no on-time fraction |
| **p95 TTFT** | Nearest-rank 95th percentile | Computed over all cohort arrivals emitting at least one token (including partials); empty means no percentile |
| **Action shares** | Action counts (including `none`) divided by `offered_arrivals` | Counts sum strictly to `offered_arrivals`; incomplete, TTFT-miss, and TPOT-miss counts can overlap |
| **Delivered bytes** | Physical link payload bytes completed | Counted over the **whole drained run**, never attributed to cohort members (one batch can serve joined requests on opposite sides of a window boundary) |

### Controlled Verification Fixtures (Distinct from Trace Evidence)

Three deterministic fixtures verify executor physics, scoring rules, and controlled contention setups independently of Mooncake trace outcomes:

1. **Forced 12-block hand crossover (synthetic):**
   ```sh
   cargo test --locked measured_hand_crossover
   ```
   Forces wait, transfer, and recompute on a 6,144-token (`768 MiB`) shared prefix with synthetic compute costs (10 ms cached tail + first decode, 100 ms cold service, 100 ms Worker A backlog). At `12.5 GiB/s`, adding one independent `768 MiB` copy shifts observed transfer TTFT from **70 ms** to **130 ms**, while waiting (**110 ms**) and recomputing (**100 ms**) remain unchanged. These are constructed service costs, not A100 timings.

2. **Four-block partial-cut hand fixture (synthetic):**
   ```sh
   cargo run --release --locked -- prefix-oracle
   cargo run --release --locked -- prefix-oracle --cut 2
   cargo run --release --locked -- prefix-oracle --scores
   ```
   Each forced row starts from fresh state and forces Worker B to copy `k` (`0..4`) of four complete blocks held at A (`0` = recompute; `--cut 5` exits nonzero with no CSV). Constructed timing: one cached background request starts decoding at `1 ms` (`120 ms` nonpreemptive phase on A, `41 ms` on B); the probe arrives at `2 ms`; the idle link takes `20 ms` per `64 MiB` block; each untransferred block adds four `2.5 ms` prefill chunks; the partial tail and first decode add `6 ms` and `4 ms`.
   - **Observed forced outcomes:** **90 / 80 / 70 / 80 / 90 ms** and `k x 64 MiB`. At `k = 2`, the copy and B's background phase both finish at `42 ms` on the event clock, and both completions apply before B dispatches the probe's first chunk.
   - **Serial score comparison (`--scores`):** Logs destination, total complete blocks used (including resident blocks), new physical bytes, distinct joined batch count and remaining bytes (observed in-flight work, not new traffic), and predicted durations from arrival in nanoseconds. Both link forecasts agree because the link starts idle: `Longest` selects 4 blocks (**90 ms** predicted); `Budgeted` selects 2 blocks (**71 ms** predicted vs. **70 ms** observed, because serial backlog charges B's full `41 ms` decode phase rather than its `40 ms` residual).

3. **Controlled contention setup check (designed, A100 timing):**
   ```sh
   cargo run --release --locked -- check-designed --config experiments/followup-v1.toml
   ```
   Verifies the 36 designed A100-timed setups specified in [`experiments/followup-v1.md`](experiments/followup-v1.md) without reading either Mooncake trace or comparing routing policies. Each run starts empty, warms A with four distinct 12-block prefixes, starts neighbor 7 on B before the probe at `5,000 ms`, measures IDs `8..16` in a fixed 3 s window (draining afterward), and emits paired IDs/ticks plus a pre-injection cache/scheduler digest. For this setup check only, tied arrivals 8 and 9 both request `B/12` (other measured arrivals use local-only routing). At `12.5 GiB/s`:
   - *Joinable injection arm:* both join the injected `768 MiB` delivery (receipt at `5,060 ms`, `768 MiB` injected, `0` routed).
   - *No-injection arm:* ID 8 starts the `768 MiB` delivery and ID 9 joins it.
   - *Independent-contention arm:* the injected and routed deliveries finish together at `5,120 ms`, sending `768 MiB` each.
   Joined remainders in the JSON report in-flight link work (visible to multiple waiters), not new bytes; receipt times come directly from the event log.

---

## 7. Mooncake FAST '25 Workload Audit

Run the workload and profile integrity audit from the repository root:

```sh
cargo run --locked -- audit --config experiments/paper.toml
```

### Provenance and Integrity Checks

- Before parsing either trace, `audit` computes SHA-256 digests over the raw JSONL bytes and verifies them against [`experiments/paper.toml`](experiments/paper.toml). Missing or modified files fail the audit; restore unmodified inputs from Git or the pinned [Mooncake FAST '25 release directory](https://github.com/kvcache-ai/Mooncake/tree/df19e4eeb8bf49836f3612d8eb7b5b76fa757ee2/FAST25-release/traces) (commit `df19e4eeb8bf49836f3612d8eb7b5b76fa757ee2`).
- `data/mooncake/` stores both unmodified full releases alongside Mooncake's [Apache 2.0 license](data/mooncake/LICENSE-APACHE) (the pinned release provides no separate trace license or `NOTICE`):
  - `data/mooncake/conversation_trace.jsonl`: **3,029,533 bytes**
  - `data/mooncake/toolagent_trace.jsonl`: **4,415,857 bytes**
- `audit` also verifies the pinned A100 timing profile digest and prints the retained request and unlimited-history potential prefix-reuse counts for the qualified `<= 8,192`-token subset (see [`profiles/qualification.md`](profiles/qualification.md)).

### Full-Release Token Length Distribution

Lengths below are **input plus output** tokens with nearest-rank percentiles across all arrivals in each unmodified release:

| Workload | Requests | Min | p50 | p95 | Max | Above 8,192 | Share |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Conversation | 12,031 | 895 | 7,255 | 40,056 | 126,527 | 5,570 | 46.30% |
| Tool/agent | 23,608 | 895 | 6,403 | 26,446 | 126,527 | 5,282 | 22.37% |

Many arrivals exceed the original Llama 3 8B 8,192-token context limit.

### Strict Loader Rules

- Retains the **one-based JSONL line number** as the request ID within its trace.
- Preserves relative millisecond timestamps and **never reorders tied arrivals** (both released files contain 1,180 distinct timestamp ticks spaced 2,997 to 3,003 ms apart).
- Fails hard on invalid records (including blank lines) or decreasing timestamps rather than skipping bad lines.
- Validates the trace guide's hash-count rule on every record in both releases: exactly one hash per 512-token block, including a final partial block when present.

---

## Development Checks

Using the pinned Rust toolchain managed by `rustup`:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```
