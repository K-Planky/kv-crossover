# Source-queue overlap: forced-cut results

> **Summary (Forced placements on designed A100 grid, not a closed-loop policy comparison, goodput gain, or trace-prevalence estimate):** Adding real precursor work on Worker A (+460.734 ms at `two_fifths` and +920.734 ms at `four_fifths`) slows local reuse `A/12` enough that a partial copy to B beats **all three endpoints (`A/12`, `B/0`, and `B/12`)** by at least 20 ms in **7 of 54 cells** (0 at `original`, 3 at `two_fifths`, and 4 at `four_fifths`, all inside the **18 elevated `some` cells**; 0 in elevated `none` or `all`). The seven global savings against the *fastest* endpoint are **95.528 to 317.679 ms**, yet **all seven probes still miss the 1,000 ms TTFT target** and none gains an on-time continuation request over its unmodified reference.

This report is step 3 of the four-part overlap study, extending [the destination-overlap forced-cut study](overlap-forced-results.md) across three Worker A setup-queue levels under the [frozen source-queue grid](overlap-source-v1.md) ([`overlap-source-v1.toml`](overlap-source-v1.toml)). All 18 `original` cells reproduce that earlier forced-cut grid exactly (0 global wins); raising Worker A's queue wait turns the four B-only interior optima into 7 global wins across both workers. Whether independent closed-loop routing actually captures those 7 wins is evaluated in [the source-queue paired-policy study](overlap-source-paired-results.md).

![Four lines, one per B-only practical win. All start below A parity. Three clear the 20 ms line at the middle source level; the fourth clears it only at the highest level.](figures/overlap-source-forced-boundary.svg)

## What ran

The run executes 54 unmodified longest / scheduler-aware / contention-aware references and 756 forced branches. At the probe, all 14 branches match the reference's ordered pre-decision events and full router view. `A/12` reuses twelve resident blocks; `B/0` recomputes; `B/1–12` waits for the named prefix. Only the probe placement changes; later arrivals use the reference router and may see different states. In each cell, forcing the reference's own placement reproduced its full events, ledger, and continuation decisions. All 18 `original` cells reproduce the destination-overlap forced-cut study exactly, with no filtering or ID renumbering.

The A busy marker is the original A blocker's first decode completion in the setup-only witness with the probe unplaced and no continuation. It is **not** a definition of probe dispatch or TTFT. The branch logs happen to show that `A/12` dispatched at that tick in all 54 cells; three prefill chunks and one decode followed before its first token. The same four cases beat both B endpoints by at least 20 ms at every A level. The B timings of those four *winning cuts* did not move; the A alternative did.

| A level | Setup busy end (ms after probe) | Actual A/12 TTFT (ms) | Practical B-only / global |
| --- | ---: | ---: | ---: |
| `original` | 1,126.200 | 1,193.237 | 4 / 0 |
| `two_fifths` | 1,586.935 | 1,653.971 | 4 / 3 |
| `four_fifths` | 2,046.935 | 2,113.971 | 4 / 4 |

## Fastest placement across both workers

The B busy/coverage controls held at all three levels (`none`/`some`/`all`: 5/9/4 each). Every cell had a unique fastest placement at tick resolution; every run completed, including the neighbor and continuations. Bold cuts are the practical global wins. No reference or forced branch fell back through drain; the maximum observed scoring work was 460 phases (not CPU time).

| B older prompt (tokens) | GiB/s | Coverage | `original` | `two_fifths` | `four_fifths` |
| ---: | ---: | --- | --- | --- | --- |
| 128 | 0.375 | none | A/12 | B/0 | B/0 |
| 128 | 0.5 | none | A/12 | B/0 | B/0 |
| 128 | 0.625 | none | A/12 | B/12 | B/12 |
| 128 | 0.875 | none | B/12 | B/12 | B/12 |
| 128 | 1.25 | none | B/12 | B/12 | B/12 |
| 128 | 12.5 | some | B/12 | B/12 | B/12 |
| 1536 | 0.375 | some | A/12 | **B/2** | **B/2** |
| 1536 | 0.5 | some | A/12 | **B/3** | **B/3** |
| 1536 | 0.625 | some | A/12 | B/12 | B/12 |
| 1536 | 0.875 | some | B/12 | B/12 | B/12 |
| 1536 | 1.25 | some | B/12 | B/12 | B/12 |
| 1536 | 12.5 | all | B/12 | B/12 | B/12 |
| 4096 | 0.375 | some | A/12 | A/12 | **B/5** |
| 4096 | 0.5 | some | A/12 | **B/7** | **B/7** |
| 4096 | 0.625 | some | A/12 | B/12 | B/12 |
| 4096 | 0.875 | all | B/12 | B/12 | B/12 |
| 4096 | 1.25 | all | B/12 | B/12 | B/12 |
| 4096 | 12.5 | all | B/12 | B/12 | B/12 |

## The cost of the seven global wins

Savings are endpoint minus interior TTFT. Drain blocks include **all** physical receipts (one block = 64 MiB), not just the focal copy. Bytes and neighbor gaps are compared with the actual unmodified reference, which did not always choose `A/12`. Neighbor gaps use consecutive tokens with both endpoints at or after the probe; positive changes mean longer gaps. There are no continuation target gains or losses for these seven branches against the reference. Against *forced `A/12`* instead, all four highest-level wins make continuation ID 8 on time where it missed on `A/12`; the three middle-level wins leave the on-time continuation set unchanged.

| A level | B prompt / GiB/s | Cut | TTFT (ms) | Saved vs A/12, B/0, B/12 (ms) | Reference | Drain blocks (cut / ref) | Neighbor Δ p95 / max (ms) |
| --- | --- | --- | ---: | --- | --- | ---: | --- |
| `two_fifths` | 1536 / 0.375 | B/2 | 1,558.443 | 95.528, 205.052, 533.367 | A/12 | 2 / 0 | +2.111 / +2.238 |
| `two_fifths` | 1536 / 0.5 | B/3 | 1,491.482 | 162.489, 272.013, 219.530 | B/12 | 5 / 12 | +1.251 / +0.000 |
| `two_fifths` | 4096 / 0.5 | B/7 | 1,551.299 | 102.672, 775.329, 162.025 | B/12 | 9 / 12 | +0.676 / +0.000 |
| `four_fifths` | 1536 / 0.375 | B/2 | 1,558.443 | 555.528, 205.052, 533.367 | B/0 | 4 / 4 | +0.000 / −0.584 |
| `four_fifths` | 1536 / 0.5 | B/3 | 1,491.482 | 622.489, 272.013, 219.530 | B/12 | 5 / 12 | +1.415 / +0.000 |
| `four_fifths` | 4096 / 0.375 | B/5 | 1,776.136 | 337.835, 550.493, 317.679 | B/12 | 9 / 12 | +0.840 / +1.292 |
| `four_fifths` | 4096 / 0.5 | B/7 | 1,551.299 | 562.672, 775.329, 162.025 | B/12 | 9 / 12 | +0.837 / +0.000 |

Across **all** forced branches vs. their references, drain ranged from 0 to 13 blocks; neighbor p95 changes ranged from −17.777 to +17.777 ms, max changes from −3.047 to +2.428 ms. Across the 3,024 branch × continuation-ID comparisons, there were no gains and 45 on-time losses (repeated interventions, not 45 distinct arrivals).

## Two event-level checks

- **Marginal cut, no link competition.** At `two_fifths`, B prompt 1536, 0.5 GiB/s, `B/2` is ready at 250 ms after the probe and dispatches at B's 322.930 ms marker. Going to `B/3` moves dispatch 53.853 ms later, including 1.783 ms waiting for a decode turn after receipt. It saves 66.961 ms of focal prefill and four neighbor-only decode turns (43.082 ms): TTFT falls 56.190 ms. `B/4` adds another 129.247 ms to dispatch but removes only 111.862 ms of those services: TTFT rises 17.385 ms. All three receipts match the idle link. The `B/3` branch receives five blocks by drain because continuation ID 8 starts a separate two-block copy after the focal receipt.
- **Later routing changes both transport and service.** At `four_fifths`, B prompt 1536, 0.375 GiB/s, going from `B/7` to `B/8` makes the last required block arrive 250 ms later, versus an idle-link increment of 166.667 ms. At +1,250 ms, ID 8 joins `B/8`'s batch with 32 MiB left **and** starts four new blocks. Sharing adds 83.333 ms to the focal receipt (+1,416.667 ms actual vs. +1,333.333 ms idle). ID 9 gets prefill before the probe, and the first decode batch changes from `[4, 7]` to `[4, 9, 11, 7]`. Dispatch moves +448.040 ms and TTFT +336.784 ms, not simply the copy delay. Across the grid, exactly twelve uncovered cuts (all at the highest A level) received later than idle by 83.333–250 ms. A join alone is not competition: in the same cell's `B/12` branch, ID 10 joins without starting new bytes, and the receipt stays at its idle tick.

## Reproduce and inspect

Run from the repository root. The pinned manifests, protocol text, and A100 profile must all match; no trace is needed. The pending file is renamed only after a successful audit. This writes under `target/overlap-source-v1/forced/` only, not the primary, follow-up, or destination-overlap output roots.

```sh
(
  out=target/overlap-source-v1/forced
  mkdir -p "$out" || exit 1
  if [ -d "$out/audit.json" ]; then
    printf '%s\n' "$out/audit.json is a directory" >&2
    exit 1
  fi
  pending=$(mktemp "$out/.audit.XXXXXX") || exit 1
  trap 'rm -f "$pending"' EXIT
  cargo run --release --locked --example check_overlap -- --source-forced > "$pending" &&
    mv -f "$pending" "$out/audit.json"
)
```

Optional figure regeneration check (with Python ≥ 3.11; `experiments/scripts/render_figures.py` reads `overlap-source-forced.json` from `--audit-cache`, defaulting to `target/audit-cache`, and writes to the positional output directory, defaulting to `experiments/figures`):

```sh
(
  set -eu
  tmp=$(mktemp -d target/overlap-source-v1/forced/fig.XXXXXX)
  trap 'rm -rf "$tmp"' EXIT
  mkdir -p "$tmp/cache"
  cp target/overlap-source-v1/forced/audit.json "$tmp/cache/overlap-source-forced.json"
  python3 experiments/scripts/render_figures.py "$tmp/figures" \
    --audit-cache "$tmp/cache" --figure overlap-source-forced-boundary.svg
  cmp "$tmp/figures/overlap-source-forced-boundary.svg" \
    experiments/figures/overlap-source-forced-boundary.svg
)
```

The deterministic JSON (~42 MiB) contains every branch, including the event stream, per-ID ledger, neighbor gaps, target deltas, and adjacent B-cut timings. `replay.comparison` reports the B-endpoint comparison and all globally fastest placements. `comparison_and_outcomes` adds the `A/12` comparison, practical global flag, focal TPOT/status, on-time continuation IDs, and selected-transfer evidence (new bytes and joined batches from the selected plan at arrival; executed receipt ticks from events). For a delayed focal batch, `competing_start_ids` names arrivals that start physical bytes before the focal receipt in event order. `null` means unavailable or not applicable, not zero. Each run's `decisions` lists projected phases and fallback flags for all scored arrivals; setup and forced placements are not scored. Paired policy outcomes are collected separately in [the source-queue paired-policy study](overlap-source-paired-results.md).

To check the original-ID baseline directly, compare each complete nested `replay` object against fresh destination-overlap forced-cut output without publishing to the older output root:

```sh
cargo run --release --locked --example check_overlap -- --forced | python3 -c '
import json, sys
old = json.load(sys.stdin)["cells"]
with open("target/overlap-source-v1/forced/audit.json") as f:
    new = [c["replay"] for c in json.load(f)["cells"] if c["source_level"] == "original"]
assert len(old) == 18 and old == new
print("18 exact destination-overlap baseline cells")
'
```
