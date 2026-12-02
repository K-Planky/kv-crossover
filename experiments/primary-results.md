# Primary Results: Synthetic Crossover, Load Sweep, and Request 1076 Burst

> **Summary (Synthetic fixture + paired Mooncake trace replay on the qualified A100 subset):**
> - **Controlled 768 MiB crossover (synthetic costs):** Adding one equal independent competing copy changes **12 of 56** CSV-selected actions away from transfer (**7** outright flips: 3 to wait, 4 to recompute; plus **5** shifts into exact ties resolved to wait). At 12,800 MiB/s and 100 ms Worker A backlog, transfer slows from **70 ms** idle to **130 ms** contested and flips to recompute (**100 ms**).
> - **Paired trace load sweep (0.5x to 4x, A100 profile):** **Aware minus nominal goodput was zero on all 24 paired windows.** Every paired nominal and aware ledger is byte-identical in actions, workers, and token timestamps, below the predeclared **+0.1 on-time requests/s** useful-gain scale.
> - **Why the gap occurred:** Contested transfer opportunities were rare (**0/274** conversation at every load; **1/845** or **0.12%** tool/agent at 0.5x and 1x, **0/845** at 2x and 4x). In the single 1x contested burst (Request 1076), Worker A's **20.749 s** estimated compute backlog hid the extra **10 ms** of link delay.

Related reports: [1x boundary controls and A100 sensitivity](boundary.md), [Request 1076 forced counterfactuals](inspect-1076.md), [held-out later-window replication](replication-results.md), [continuous trace policy matrix](trace-matrix-results.md), [interactive demo guide](../demo/README.md), [simulator architecture](../ARCHITECTURE.md), and [experiments index](README.md).

---

## Controlled 768 MiB crossover map (synthetic fixture)

This crossover map uses a constructed synthetic service table, **not** Vidur A100 timings or measured trace goodputs. It isolates when copying a shared 12-block prefix (6,144 tokens, 768 MiB = K and V x 32 layers x 8 KV heads x 128 elements x 2 bytes/element) beats waiting on a busy resident worker or recomputing on a cold free worker.

![Forced-action crossover map comparing an idle link against one independent 768 MiB competing copy](figures/crossover-summary.svg)

Each of the 56 grid points (7 bandwidths from 3,200 to 38,400 MiB/s by 8 Worker A backlogs from 0 to 120 ms) replays the same arrival three times from fresh state:

- Worker A holds all 12 shared blocks; Worker B starts cold and free.
- The synthetic service table fixes prefix-hit tail processing plus first decode at **10 ms** and cold service at **100 ms**.
- A fully cached background request on A supplies the indicated backlog (absent at `0 ms`).
- In the right panel, one distinct **768 MiB** competing delivery shares the link equally from arrival and adds no compute work.

Under contention, **12 of 56** CSV-selected actions change away from transfer: **7** outright flips to a uniquely faster alternative (**3** to wait, **4** to recompute) plus **5** shifts from transfer into exact ties (**3** wait/transfer, **2** wait/recompute) resolved to wait by tie-break.

| Link state at 12,800 MiB/s (12.5 GiB/s) | Worker A backlog | Wait on A | Transfer A -> B | Recompute on B | Fastest action |
|---|---:|---:|---:|---:|---|
| Idle link | 20 ms | **30 ms** | 70 ms | 100 ms | Wait |
| Contested (1 independent 768 MiB copy) | 20 ms | **30 ms** | 130 ms | 100 ms | Wait |
| Idle link | 100 ms | 110 ms | **70 ms** | 100 ms | Transfer |
| Contested (1 independent 768 MiB copy) | 100 ms | 110 ms | 130 ms | **100 ms** | Recompute |

`target/paper/crossover.svg` and `target/paper/crossover.csv` record all three **observed** simulated TTFTs in nanoseconds, not router forecast scores. The map gives one winner per sampled point rather than a continuous boundary. The 70 -> 130 ms shift that flips transfer to recompute is this synthetic crossover, not a measured trace gain.

---

## Frozen trace protocol

All paired trace inputs and targets were frozen in [`paper.toml`](paper.toml) before comparing policies. No trace pilot was used to set targets, and there is no sampling or RNG seed.

- **Hardware and subset:** Two identical single-A100 workers (48 GiB KV budget each, 128-token prefill chunks, decode batch cap 8, shared equally divided 12.5 GiB/s link) using the verified Vidur A100 profile ([profile guide](../profiles/README.md)) and the qualified positive-length `<= 8,192`-token Mooncake FAST '25 subset ([hardware qualification](../profiles/qualification.md)).
- **Interactive targets (design goals, not a claim about user preferences):** Allow **TTFT <= 1,000 ms** to start and require at least 10 tokens/s thereafter (**mean TPOT <= 100 ms** when at least two tokens emit). Target equality passes; incomplete responses count as misses.
- **Useful-gain scale:** At a given trace and load, tracking link contention is called worthwhile if pooled `aware minus nominal` goodput reaches at least **+0.1 on-time requests/s** (at least one extra successful interaction per ten seconds on the same hardware). Pooled goodput sums on-time counts over summed measurement seconds; per-window deltas are also reported, including ties and losses.
- **Windows and load scaling:** Each workload uses the first three spaced 60 s source windows (`[30,000, 90,000)`, `[120,000, 180,000)`, and `[210,000, 270,000)` ms), fixed by source time rather than chosen for overlap or outcomes. Each window starts independently from empty state with **30 s** preceding source warm-up, **60 s** measured arrivals, and **30 s** follow-up, then drains. All times relative to warm-up start (including window boundaries) are divided by the offered-load multiplier (`0.5x`, `1x`, `2x`, `4x`), and goodput divides by the scaled measurement duration. Original one-based line IDs, source timestamps, and file tie order are identical across all four policies (`shortest`, `local`, `nominal`, `aware`).

---

## Paired workload results (0.5x to 4x load sweep)

**Aware minus nominal goodput was zero on all 24 paired windows** (3 windows x 4 loads x 2 traces). All 24 paired nominal and aware ledgers are byte-identical, including actions, workers, and token endpoints, not merely goodput.

### Nominal minus local goodput by window

Enabling KV transfer itself (nominal vs. local cache-aware) had mixed effects across loads. Cells below show `nominal minus local` goodput in on-time requests/s for the three windows in source order (`30 s`, `120 s`, `210 s`, rounded to three decimals):

| Load | Conversation (`30 s, 120 s, 210 s`) | Tool/agent (`30 s, 120 s, 210 s`) |
|---:|---|---|
| 0.5x | `0, +0.033, +0.008` | `0, +0.017, +0.017` |
| 1x | `0, +0.133, 0` | `-0.017, -0.017, +0.083` |
| 2x | `-0.033, -0.033, 0` | `0, 0, 0` |
| 4x | `0, 0, 0` | `0, 0, 0` |

### Pooled goodput across all four policies

Conversation and Tool/agent are reported separately (never pooled across workloads). Across the three fixed windows, the qualified cohorts contain **274** conversation arrivals (`82 + 98 + 94`) and **845** tool/agent arrivals (`242 + 325 + 278`).

| Trace | Load | Measured duration | Offered (req/s) | Shortest (req/s) | Local (req/s) | Nominal (req/s) | Aware (req/s) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Conversation | 0.5x | 360 s | 0.761 | 0.447 | 0.456 | 0.469 | 0.469 |
| Conversation | 1x | 180 s | 1.522 | 0.617 | 0.689 | 0.733 | 0.733 |
| Conversation | 2x | 90 s | 3.044 | 0.422 | 0.622 | 0.600 | 0.600 |
| Conversation | 4x | 45 s | 6.089 | 0.000 | 0.000 | 0.000 | 0.000 |
| Tool/agent | 0.5x | 360 s | 2.347 | 1.197 | 1.239 | 1.250 | 1.250 |
| Tool/agent | 1x | 180 s | 4.694 | 1.817 | 1.911 | 1.928 | 1.928 |
| Tool/agent | 2x | 90 s | 9.389 | 0.000 | 0.000 | 0.000 | 0.000 |
| Tool/agent | 4x | 45 s | 18.778 | 0.000 | 0.000 | 0.000 | 0.000 |

### Contested transfer opportunities and caveats

`contested_opportunity` is evaluated **before choosing**: at least one feasible remote plan would receive bytes while an active physical batch **not joined by that plan** is using the link. Each arrival is counted once regardless of whether it waits, copies, recomputes, or is rejected.

- **Conversation (nominal):** **0/274** at every load (`0.5x`, `1x`, `2x`, `4x`).
- **Tool/agent (nominal):** **1/845 (0.12%)** at `0.5x` and **1/845 (0.12%)** at `1x`, then **0/845** at `2x` and `4x`.
- At `0.5x`, the single contested arrival was **Request 1514**, which waited locally rather than transferring. Neither contested arrival (Request 1514 at `0.5x`, Request 1076 at `1x`) changed the router's choice.
- The four load levels replay the **same cohorts** under different arrival-rate scalings; they are not independent samples.
- At `4x` load (and `2x` for tool/agent), all policies missed every measured arrival's combined target: equal zero goodput does not imply equal latency.
- The comparison ran on one Intel Core i5-12500H under WSL2 using the published A100 timing profile, without a GPU.

Generated files in `target/paper/`: `{conversation,toolagent}-goodput.svg` (matched axes within each workload showing offered arrivals/s and on-time arrivals/s pooled by measurement duration), `pooled.csv` (plotted points), `windows.csv` (per-window diagnostics), `deltas.csv` (within-window policy goodput differences), and the 96 `{trace}-{load}-{start}-{policy}.csv` ledgers (including warm-up and follow-up; replay timestamps are relative to warm-up start in nanoseconds, while `window_start_ms` in summaries is unscaled source time).

See the [boundary report](boundary.md) for 1x controls (unique prefixes, 16x bandwidth, and 100 ms delayed telemetry) and the separate analytic A100 sensitivity table.

---

## Request 1076 burst: two copies at the same tick, no routing flip

**Post-selected tool/agent burst (`1x`, window starting at source 120 s), not an estimate of how common contention is.** On `target/paper/burst-nominal.svg`, time zero is replay **89.999 s** (source 179.999 s); compare the same IDs on `burst-{shortest,local,aware}.svg` (simultaneous marks can coincide).

Each released Mooncake trace contains **1,180 distinct timestamp ticks spaced 2,997 to 3,003 ms apart**. Replay preserves tied arrivals in file order. This co-arrival is a property of the quantized released trace, not evidence of sub-millisecond production co-arrival.

At replay `89.999 s`, Requests **1061** and **1076** arrive on the same tick in that order:

1. Nominal starts sending two 64 MiB blocks (**128 MiB**) to Worker B for Request 1061.
2. Request 1076 has **7,173 prompt tokens**. Worker A already holds **6,144 tokens** (12 blocks); Worker B holds **7,168 tokens** (14 blocks). Transferring the two missing blocks (128 MiB) to A leaves 5 tokens of local prefill.
3. **Forecasts vs. observed receipts:** Both link forecasts observe the 128 MiB in flight to B. Nominal predicts A's blocks will be ready at **+10 ms**; aware predicts **+20 ms**. Both pairs of blocks physically arrive at **+20 ms**.
4. **The queue hides the extra 10 ms:** Worker A's serial estimated backlog is **20.749 s**. On this snapshot, predicted TTFT is **20.774 s** for transfer to A, **20.925 s** for recomputing the suffix on A, and **21.572 s** for waiting on B. Both nominal and aware choose transfer.
5. **Forecast vs. observed latency:** Request 1076's actual TTFT is **4.466 s**; the serial backlog estimate is an unbatched work proxy, not a reservation on the scheduler.

### Observed TTFT and mean TPOT across policies

Cells below report **observed** `TTFT / mean TPOT` in ms (rounded) from each policy's full run:

| Request ID | Shortest queue | Local cache-aware | Nominal = aware |
|---|---|---|---|
| 935 (already decoding) | wait A, 482 / 34 | wait B, 484 / 29 | copy A, 990 / 30 |
| 1061 | wait B, 3574 / 34 | recompute A, 3697 / 25 | copy B, 2194 / 27 |
| 1076 | wait A, 2675 / 79 | wait B, 2781 / 65 | copy A, 4466 / 29 |

- Request 935 meets both targets under all four policies; Requests 1061 and 1076 miss the 1,000 ms TTFT target but meet the 100 ms TPOT target everywhere.
- On Worker A in the nominal run, Request 935 emits tokens at **+21.0 ms** and **+82.1 ms**. Two **128-token prefill chunks for Request 1039** finish between those emissions, demonstrating that a response's token gap includes other prompts' compute rather than decode alone.
- **Causal scope:** The local-only and shortest-queue runs already had different cache contents and queues before Request 1076 arrived; their latencies are **not** the isolated effect of changing one forecast. For same-state forced branches (including the budgeted one-block copy `A/13`), see the [Request 1076 decision card](inspect-1076.md).

### Burst log schema

- `burst-*-scores.csv`: scores every feasible three-action candidate twice (`Nominal` and `ContentionAware`) before each tied arrival is placed. `forecast_winner` marks the lowest predicted TTFT under that forecast, not the executed baseline action. Backlog, block readiness, and TTFT are predicted durations from arrival in nanoseconds; `prefix_blocks` is the **total** prefix after a transfer, not newly sent blocks.
- `burst-*-events.csv`: records actual event-clock timestamps (ns) from **-500 ms to +5,000 ms** around the burst: one row per arrival, received block, finished prefill chunk (quantity in tokens), emitted token, or capacity failure. Join by original line ID to the ordinary ledger for outcomes outside the crop.

---

## Reproduce and reconcile

Prerequisites: a checkout with a native linker, `rustup` (network access needed on first run to fetch the pinned Rust toolchain and locked crates unless pre-cached), and Python 3.11+ (standard library only). Both Mooncake FAST '25 traces in `data/mooncake/` and the A100 profile in `profiles/a100.csv` are tracked in the repository; no GPU, Vidur install, or external trace download is required. Once compiled, the release replay takes about 1 second on an Intel Core i5-12500H.

From the repository root:

```sh
cargo run --release --locked -- reproduce --config experiments/paper.toml
```

After the command prints **Complete results**, reconcile the 96 ledgers, burst logs, and 1x boundary controls:

```sh
python3 experiments/scripts/check_comparison.py
python3 experiments/scripts/check_burst.py
python3 experiments/scripts/check_boundary.py
```

**Atomic publish, reruns, and cleanup:** `reproduce` stages output in a sibling `target/paper.pending/` directory first. Any input or verification failure leaves a previously published `target/paper/` untouched (never present a prior directory as the output of a failed attempt). On success, the prior complete directory moves to the first unused `target/paper.previous-N/`, and the new set publishes atomically to `target/paper/` with a `COMPLETE` marker. Use one writer per destination and move unmarked older directories aside first. After an interruption, stop any writer, inspect and move `target/paper.pending/` aside, then rerun (a numbered backup may still hold the last complete run). To rehearse from scratch, copy any outputs you wish to keep **outside** `target/`, run `cargo clean`, and reproduce again; `cargo clean` removes generated results and backups along with build artifacts, not tracked inputs.
