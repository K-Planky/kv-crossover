# What Would Make Tracking This Link Worthwhile?

> **Summary (Paired 1x trace controls on the qualified A100 subset + isolated analytic A100 sensitivity):**
> - **Not on the measured workloads.** Aware minus nominal goodput is zero in every frozen window and at every pooled load, below the predeclared **+0.1 on-time requests/s** threshold.
> - **Why contention did not flip routing:** In nominal 1x runs, just **1 of 845** tool/agent arrivals and **0 of 274** conversation arrivals could overlap a feasible transfer with an independent copy, and compute backlog hid the link delay on that single arrival ([Request 1076 burst](primary-results.md#request-1076-burst-two-copies-at-the-same-tick-no-routing-flip)).
> - **Single-condition controls stay tied:** Changing prefix reuse, scaling bandwidth to 16x (200 GiB/s), or delaying state reports by 100 ms changes total on-time counts dramatically, yet nominal and aware still produce **identical ledgers within every condition**.
> - **Analytic sensitivity shows where the boundary moves:** Holding the 768 MiB prefix fixed on the Vidur A100 timing table, scaling compute speed or link bandwidth by `0.5x` to `2x` shifts the isolated decision between wait and transfer (cold recompute at 834.696 ms stays slower across all nine compute/bandwidth cells).

A simpler nominal router ties contention-aware routing across these measured workloads, and a local-only router even outperforms nominal in some windows (for example, conversation at `2x` in [primary results](primary-results.md)). These findings do not establish equivalence on other trace windows, longer contexts omitted by the 8,192-token A100 qualification cap ([hardware qualification](../profiles/qualification.md)), or different interconnects.

---

## Change one condition at 1x trace speed

Run the primary reproduction command from [primary results](primary-results.md#reproduce-and-reconcile), then verify all four 1x conditions:

```sh
python3 experiments/scripts/check_boundary.py
```

Each control reuses both Mooncake traces, all three original-speed (`1x`) windows, warm-up, follow-up, latency targets, and full drain. Every cell reports the pooled on-time count for **each** of nominal and aware across the three windows; divide by **180 measured seconds** for on-time goodput (requests/s).

| Condition | Conversation (274 offered) | Tool/agent (845 offered) | Nominal vs. aware ledger diffs |
|---|---:|---:|---:|
| Matched primary run | 132 | 347 | 0 |
| Request-unique prefix | 93 | 0 | 0 |
| 16x bandwidth (200 GiB/s) | 132 | 347 | 0 |
| 100 ms old reports | 80 | 192 | 0 |

### What each control changes

- **Request-unique prefix (`unique`):** Replace the root hash of every prompt with its source line ID while preserving lengths and arrival timestamps. No two requests can match a complete leading block, so neither policy transfers and both produce identical choices and token timestamps throughout their ledgers. Removing prefix reuse hurts both policies (`132 -> 93` conversation; `347 -> 0` tool/agent); that drop measures the value of prefix reuse, which is separate from tracking concurrent copies.
- **Ample bandwidth (`ample`, 16x = 200 GiB/s):** Scale the physical link rate and both link forecasts up by 16x together. Faster delivery alone did not change pooled on-time counts here (`132` and `347`).
- **Delayed reports (`delayed`, 100 ms old):** At arrival, the scorer receives the cache, queue, completed-output mean, and link state sampled **100 ms earlier** (empty at startup). To avoid storing full cache histories, replay samples the prompt's report at the earlier tick, after completions and before tied arrivals. No placement happens until arrival, and the scorer does not extrapolate. Admission still checks live state: local placement requires space on the chosen worker and reuses its actual resident prefix; a transfer requires that exact prefix length still to be the advertised feasible plan. Otherwise the arrival is rejected and counted as a miss, with no retry or fresh reranking. Staleness hurt both policies (`132 -> 80`; `347 -> 192`). Because queue, cache, and link telemetry are delayed together, this joint control does **not** isolate stale link state alone.

`experiments/scripts/check_boundary.py` verifies all arrival IDs and timestamps against the matched reference and compares **complete ledgers** (including warm-up and follow-up outside the measured window) between nominal and aware. Ledgers are identical **within** each condition, not necessarily across conditions.

---

## Why the boundary moves (isolated analytic sensitivity)

In the controlled synthetic map with Worker B free ([primary results](primary-results.md#controlled-768-mib-crossover-map-synthetic-fixture)), subtracting common post-prefix service from all three paths leaves three quantities: Worker A's backlog, cold prefill saved, or transfer time. Transfer must beat **both** local alternatives. On the hand map at 12,800 MiB/s and 100 ms backlog, those remaining costs are **100 ms** (wait), **90 ms** (recompute), and **60 ms** (idle copy); doubling copy time to **120 ms** with one equal competitor makes recompute win.

As a separate **analytic sensitivity** (not a queue simulation or measured trace goodput), keep the same 768 MiB (6,144-token, 12-block) prefix and replace hand costs with the verified Vidur A100 timing table (`profiles/a100.csv`, batch size 1, 128-token chunks):

- Fix Worker A unavailable for one cold 512-token prefill plus one decode: **73.818 ms** (`73,818,435 ns`). This is an imposed backlog, not a claim that the scheduler serves whole requests serially.
- Avoiding the first 48 prefill chunks (6,144 tokens) saves **834.696 ms** (`834,695,791 ns`).
- Scaling all compute times (including the imposed backlog) by `0.5x`, `1x`, or `2x` scales the cheaper local alternative (waiting on A) to **36.909 ms**, **73.818 ms**, or **147.637 ms**.
- At baseline `1x` bandwidth (`12.5 GiB/s`), transferring 768 MiB takes **60 ms** idle or **120 ms** contested (`0.5x` bandwidth: 120 / 240 ms; `2x` bandwidth: 30 / 60 ms).

`experiments/scripts/check_boundary.py` computes all nine compute-by-bandwidth cells directly from `profiles/a100.csv`:

| Compute scale | Imposed A backlog (ms) | 0.5x BW (6.25 GiB/s) Idle / Contested | 1x BW (12.5 GiB/s) Idle / Contested | 2x BW (25 GiB/s) Idle / Contested |
|---:|---:|---|---|---|
| 0.5x | 36.909 | wait / wait | wait / wait | transfer / wait |
| 1x | 73.818 | wait / wait | **transfer / wait** | transfer / transfer |
| 2x | 147.637 | **transfer / wait** | transfer / transfer | transfer / transfer |

At baseline `1x` bandwidth, faster compute (`0.5x`) favors waiting in both link states, baseline compute (`1x`) flips from transfer to wait under contention, and slower compute (`2x`) favors transferring in both states. At baseline compute (`1x`), halving bandwidth gives wait/wait while doubling gives transfer/transfer.

These are isolated decision boundaries, **not** measured trace goodputs. Doubling copy time assumes one equally sized independent copy starting simultaneously on one equally shared bottleneck; different remaining sizes, topologies, priorities, or future starts need not incur a 2x penalty.

---

## From the papers to this decision

Prefix reuse depends on the entire leading block path; once two prompts diverge, any later matching block hash represents a different attention context and cannot be reused:

```mermaid
flowchart LR
    B1["Block b1"] --> DOTS["..."] --> B12["Block b12 (last shared full block)"]
    B12 --> P1["Prompt 1: block x"]
    B12 --> P2["Prompt 2: block y (partial tail, compute locally)"]
```

- **[RadixAttention (SGLang)](https://proceedings.neurips.cc/paper_files/paper/2024/hash/724be4472168f31ba1c9ac630f15dec8-Abstract-Conference.html):** Defines the prefix tree semantics. Here cache identity is the full leading hash path, and only complete 512-token blocks can be transferred.
- **[Preble](https://proceedings.iclr.cc/paper_files/paper/2025/hash/5bc342f48de8264779952fac378f96dc-Abstract-Conference.html):** Motivates trading cache locality against worker load: wait for a longer resident match only when saved prefill service exceeds extra queueing delay. Our local baseline sums estimated backlog and remaining profiled service; it is not Preble's full scheduler.
- **[Mooncake Algorithm 1](https://www.usenix.org/system/files/fast25-qin.pdf#page=9):** Compares placement costs across queueing, KV transfer, and prefill. We overlap queue and transfer, keep the placement rule fixed, and use Mooncake's released traces to ask specifically whether observing *other* concurrent transfers matters.
- **[DistServe](https://www.usenix.org/conference/osdi24/presentation/zhong-yinmin):** Separates time-to-first-token (TTFT) from sustaining generation speed (TPOT), showing that improving one need not meet the other. We adopt the two latency targets without disaggregating prefill and decode workers.
- **[Vidur](https://proceedings.mlsys.org/paper_files/paper/2024/hash/b74a8de47d2b3c928360e0a011f48351-Abstract-Conference.html):** Grounds phase durations in measured operator shapes via the exported A100 predictor rather than a flat per-token cost. The sensitivity table above explains why A100 findings should not simply be extrapolated to another GPU or chunk size.
