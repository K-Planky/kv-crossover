# What would make tracking this link worthwhile?

**Not on the measured workloads.** Aware minus nominal is zero in every frozen
window and hence at every pooled load, below the predeclared +0.1 on-time
requests/s threshold. In nominal runs at 1×, just 1 of 845 tool/agent arrivals
and 0 of 274 conversation arrivals could overlap a feasible transfer with an
independent copy. The [burst](../README.md#two-copies-at-the-same-tick-but-no-routing-flip)
shows why even that one did not flip: compute was the later prerequisite.
A simpler nominal router ties here; a local-only router even beats nominal in
some windows (e.g. conversation at 2×). This does not establish equivalence
on other windows, longer contexts, or different fabrics.

## Change one condition at 1× trace speed

Run the README's reproduce command, then `python3 experiments/check_boundary.py`.
The controls reuse both traces, all three original-speed windows, warm-up,
follow-up, targets and drain. Each cell below is the number on time for
**each** of nominal and aware; divide by 180 measured seconds for goodput.

| Condition | Conversation (274 offered) | Tool/agent (845 offered) |
|---|---:|---:|
| Matched primary run | 132 | 347 |
| Request-unique prefix | 93 | 0 |
| 16× bandwidth (200 GiB/s) | 132 | 347 |
| 100 ms old reports | 80 | 192 |

* **Unique:** replace the root hash of every prompt with its line ID, preserving
  lengths and all arrival times. No two requests can match a complete leading
  block; same choice and same token times throughout both policies' ledgers.
  Losing reuse hurts both. That is separate from the effect of tracking copies.
* **Ample:** speed up the physical link and both estimates together. Faster
  delivery alone did not change the pooled on-time counts here.
* **Delayed:** at arrival the scorer gets the cache, queue, completed-output
  mean and link state from 100 ms earlier (empty at startup). To avoid saving
  whole cache histories the replay samples the report for this prompt at the
  earlier tick, after completions and before tied arrivals. No placement occurs
  until arrival. It does not extrapolate. Admission still checks current state:
  local placement needs room on the chosen worker and uses its actual prefix;
  a transfer requires that exact prefix length still be the advertised feasible
  plan. Otherwise reject and count a miss, without retry or fresh reranking.
  Staleness hurt both policies; this joint delay does not isolate the effect of
  stale link information alone.

The check pairs all arrival IDs and times with the reference and compares
complete ledgers (including outside the window) between forecasts. The ledgers
are identical within each condition, not necessarily across conditions.

## Why the boundary moves

For the controlled map's free B, subtract service with the prefix from all
three paths. What remains is A's backlog, cold prefill saved, or transfer time.
Copy must beat **both** alternatives. On the hand map these are 100, 90 and
60 ms: double the transfer time with one equal competitor and recompute wins.

As a separate **analytic sensitivity**, keep that 768 MiB prefix and use the
selected A100 table instead of hand costs. Fix A unavailable for the time of
one cold 512-token prefill plus one decode (73.818 ms); this is an imposed
backlog, not a claim that the scheduler serves whole requests serially.
Avoiding the first 48 chunks saves 834.696 ms. Scaling all compute times
(including this backlog) by 0.5, 1 or 2 scales the cheaper local alternative
to 36.909, 73.818 or 147.637 ms. At 12.5 GiB/s the idle copy takes 60 ms,
or 120 ms contested: faster compute favors waiting in both cases, baseline
compute flips from transfer to wait, slower compute favors copying in both.
At baseline compute, halving bandwidth gives wait/wait, doubling gives
transfer/transfer. The script calculates all nine combinations from the table.
These are decision boundaries, not measured trace goodputs. The doubling
assumes one equally sized independent copy starting together on one equally
shared bottleneck; different remaining sizes, topology, priorities or future
starts need not produce that penalty.

## From the papers to this decision

```
prompt 1   [b1]— ... —[b12]—[x]
prompt 2   [b1]— ... —[b12]—[y: partial tail]
           └── reusable ──┘  └── compute locally
```

[RadixAttention (SGLang)](https://proceedings.neurips.cc/paper_files/paper/2024/hash/724be4472168f31ba1c9ac630f15dec8-Abstract-Conference.html)
explains the tree: after divergence, a later matching hash is not the same
attention context. Here cache identity is the entire leading path; only full
blocks can move. [Preble](https://proceedings.iclr.cc/paper_files/paper/2025/hash/5bc342f48de8264779952fac378f96dc-Abstract-Conference.html)
motivates trading locality for load: wait for a longer local match only when
its saved service exceeds its extra queueing. Our local score sums estimated
backlog and remaining profiled service; it is not Preble's full scheduler.
[Mooncake Algorithm 1](https://www.usenix.org/system/files/fast25-qin.pdf#page=9)
compares placement costs including queue, transfer and prefill. We overlap
queue and transfer, keep the placement rule fixed, and use its released traces
to ask specifically whether observing *other* transfers matters.
[DistServe](https://www.usenix.org/conference/osdi24/presentation/zhong-yinmin)
distinguishes waiting for the first token from sustaining generation speed:
improving one need not meet the other. We borrow the two targets, not
disaggregated prefill/decode workers.
[Vidur](https://proceedings.mlsys.org/paper_files/paper/2024/hash/b74a8de47d2b3c928360e0a011f48351-Abstract-Conference.html)
grounds service in measured shapes via the exported predictor, rather than a
constant time per token. The sensitivity is why the A100 conclusions should
not simply be transferred to a different worker or chunk size.
