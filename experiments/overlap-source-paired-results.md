# Source-queue overlap: paired policy results

> **Summary (Paired policy comparison on designed A100 grid, not a revision of the destination-overlap tie or a trace-prevalence estimate):** **Verdict: useful on this grid, though not as a goodput gain.** Budgeted routing captured **all 7 of 7** global interior-cut wins from [the source-queue forced-cut study](overlap-source-forced-results.md). Across the 18 preregistered elevated-`some` primary cells, it changed mean focal TTFT by **−76.743 ms** and mean drain traffic by **−78.222 MiB/cell** (**−1,408 MiB** across the full 54-cell grid), passing both benefit paths and all full-grid guards. Yet all seven faster probes still missed the 1,000 ms TTFT target: on-time goodput stayed tied at **243 of 270** measured arrivals (**1.800 req/s**) with zero changes in which IDs met both targets, while mean focal TPOT rose **+0.668 ms** in the primary slice (+0.223 ms full grid; **0 TPOT misses**).

This report is step 4 of the four-part overlap study, testing closed-loop policy routing under the [frozen source-queue grid](overlap-source-v1.md) ([`overlap-source-v1.toml`](overlap-source-v1.toml)). Its 18 `original` cells reproduce the [destination-overlap paired-policy tie](overlap-paired-results.md) exactly; its 36 elevated-source cells test whether the wider menu captures the 7 global interior wins identified in [the source-queue forced-cut study](overlap-source-forced-results.md).

![Paired policy trade-offs. All seven changed cuts save 95.5 to 317.7 ms of focal TTFT. Five save drain bytes, one ties, and one sends 128 MiB more.](figures/overlap-source-paired-tradeoffs.svg)

## Same probe view: prediction versus forced execution

Each of the 54 cells starts both menus independently with the same setup, arrivals, scheduler-aware compute forecast, and contention-aware link forecast. The common probe view is checked before scoring. `A/12` is local reuse; `B/0` recomputes; at the probe, `B/1–12` copy that many complete blocks. The setup-only source marker shifts by 460.734 or 920.734 ms in the elevated levels; it is not a definition of probe dispatch or TTFT. `some` means some but not all positive cuts can arrive by the **reference** zero-copy B busy marker.

The forced branches in [the source-queue forced-cut study](overlap-source-forced-results.md) retain the longest-only continuation, including when forcing an interior cut. On the common view, both menus give `A/12` the same estimate: 1,677.202 ms at `two_fifths` and 2,137.202 ms at `four_fifths`, vs. 1,653.971 ms and 2,113.971 ms forced. In all seven changed cells, the chosen interior cut beat `A/12` in **both** the forecast and the forced measurement. The selected cuts were the unique fastest forces across both workers, not forecast-induced moves away from a still-faster A. The remaining 47 cells kept the same probe placement.

| A level | B tokens / GiB/s | Longest → budgeted | Predicted TTFT L / B (ms) | Forced TTFT L / B (ms) |
| :--- | ---: | :--- | ---: | ---: |
| `two_fifths` | 1536 / 0.375 | A/12 → B/2 | 1677.202 / 1564.015 | 1653.971 / 1558.443 |
| `two_fifths` | 1536 / 0.5 | B/12 → B/3 | 1599.117 / 1497.054 | 1711.012 / 1491.482 |
| `two_fifths` | 4096 / 0.5 | B/12 → B/7 | 1594.763 / 1553.959 | 1713.325 / 1551.299 |
| `four_fifths` | 1536 / 0.375 | B/0 → B/2 | 1769.964 / 1564.015 | 1763.495 / 1558.443 |
| `four_fifths` | 1536 / 0.5 | B/12 → B/3 | 1599.117 / 1497.054 | 1711.012 / 1491.482 |
| `four_fifths` | 4096 / 0.375 | B/12 → B/5 | 2094.023 / 1779.648 | 2093.815 / 1776.136 |
| `four_fifths` | 4096 / 0.5 | B/12 → B/7 | 1594.763 / 1553.959 | 1713.325 / 1551.299 |

The models did not always get the **endpoint** ranking right. For example, at `two_fifths`, 1,536 tokens, and 0.5 GiB/s, longest-only predicted `B/12` faster than `A/12`, but the forced `B/12` branch was 57.041 ms slower. `B/3` still saved 162.489 ms against forced `A/12`. Beating the chosen longest-only endpoint is not the same as beating its fastest available alternative.

## Independent paired execution

The realized focal TTFTs happened to match the selected forces at tick resolution, but the continuations did not always take the same paths. In the seven cells below, positive time or byte deltas mean a budgeted regression (budgeted minus longest). The other 47 cells tie on placements, TTFT, TPOT, bytes, targets, and neighbor gaps. Original IDs 6–10 are measured at baseline; at the two elevated levels they are 7–11. The corresponding neighbor is ID 3 / ID 4, outside the measured cohort. Every row is in the audit.

| A level | B tokens / GiB/s | Actual focal Δ TTFT (ms) | Actual focal Δ TPOT (ms) | Drain MiB L → B | Neighbor Δ p95 / max gap (ms) |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `two_fifths` | 1536 / 0.375 | −95.528 | −0.414 | 0 → 128 | +2.111 / +2.238 |
| `two_fifths` | 1536 / 0.5 | −219.530 | +2.223 | 768 → 320 | +1.251 / 0 |
| `two_fifths` | 4096 / 0.5 | −162.025 | +2.231 | 768 → 576 | +0.676 / 0 |
| `four_fifths` | 1536 / 0.375 | −205.052 | +0.027 | 256 → 256 | 0 / −0.584 |
| `four_fifths` | 1536 / 0.5 | −219.530 | +2.230 | 768 → 320 | +1.415 / 0 |
| `four_fifths` | 4096 / 0.375 | −317.679 | +3.480 | 768 → 512 | +0.990 / +0.749 |
| `four_fifths` | 4096 / 0.5 | −162.025 | +2.242 | 768 → 576 | +0.837 / 0 |

Replacing `A/12` spends 128 MiB that local reuse did not need. Replacing `B/0` shifts two of the four drain blocks from continuation ID 8 to the probe, so total bytes tie. Replacing `B/12` saves 192–448 MiB per changed cell, after counting later arrivals, not just the probe's copy. For example, at the highest A level, 4,096 tokens, and 0.375 GiB/s, longest-only receives 12 blocks at +2,000 ms; ID 10 joins that batch without sending more bytes. Budgeted receives five probe blocks at +833.333 ms and three new blocks at +1,750 ms for ID 8 (`B/11` rather than `A/12`); ID 10 reuses at A instead. The forced `B/5` branch in the source-queue forced-cut study instead sends **four** new blocks for ID 8 under its longest-only continuation. This changes drain bytes and later service, not the focal first-token tick in this case. Across all 216 continuation pairs, two placements change and TTFT improves/ties/regresses in 9/190/17 pairs. In that same cell, ID 9 retains `B/0` but waits 399.471 ms longer for its first token (249.168 → 648.639 ms), still within target. Meeting the registered guards is not a claim that every other request got faster.

## Slices and frozen verdict

Every cell contributes five requests and 2.5 measured seconds, followed through drain. `L/B` means longest-only/budgeted. Wins, ties, and losses are focal first-token comparisons at tick resolution; none is missing. Drain bytes count each physical receipt once, never a second time for a join. Neighbor p95 is nearest rank on consecutive gaps with both endpoints at or after the probe, through drain. Cells are not independent deployments.

| A level / regime | Cells | TTFT wins / ties / losses | Mean Δ TTFT (ms) | On time / offered (each) | On time/s (each) | Drain MiB L / B |
| :--- | ---: | :--- | ---: | ---: | ---: | ---: |
| `original` / none | 5 | 0 / 5 / 0 | 0 | 22 / 25 | 1.760 | 1536 / 1536 |
| `original` / some | 9 | 0 / 9 / 0 | 0 | 39 / 45 | 1.733 | 2304 / 2304 |
| `original` / all | 4 | 0 / 4 / 0 | 0 | 20 / 20 | 2.000 | 3072 / 3072 |
| `two_fifths` / none | 5 | 0 / 5 / 0 | 0 | 22 / 25 | 1.760 | 2432 / 2432 |
| `two_fifths` / some | 9 | 3 / 6 / 0 | −53.009 | 39 / 45 | 1.733 | 5376 / 4864 |
| `two_fifths` / all | 4 | 0 / 4 / 0 | 0 | 20 / 20 | 2.000 | 3136 / 3136 |
| `four_fifths` / none | 5 | 0 / 5 / 0 | 0 | 22 / 25 | 1.760 | 2432 / 2432 |
| `four_fifths` / some | 9 | 4 / 5 / 0 | −100.476 | 39 / 45 | 1.733 | 6400 / 5504 |
| `four_fifths` / all | 4 | 0 / 4 / 0 | 0 | 20 / 20 | 2.000 | 3072 / 3072 |
| **Original-ID baseline (exact destination-overlap parity)** | **18** | **0 / 18 / 0** | **0** | **81 / 90** | **1.800** | **6912 / 6912** |
| **Elevated `some` (primary)** | **18** | **7 / 11 / 0** | **−76.743** | **78 / 90** | **1.733** | **11776 / 10368** |
| **Full grid** | **54** | **7 / 47 / 0** | **−25.581** | **243 / 270** | **1.800** | **29760 / 28352** |

- **Both paths pass.** Seven strict interior probe cuts occur in the primary slice. Mean focal TTFT saving of 76.743 ms exceeds 20 ms; mean traffic saving of 78.222 MiB/cell exceeds 64 MiB with no mean TTFT regression (limit 5 ms). Grid drain falls by 1,408 MiB. The positive latency result is not a claim about generation speed: mean focal TPOT grows by 0.668 ms in the primary slice and by 0.223 ms across the grid; there are no TPOT misses.
- **Every guard passes.** Both arms emit a probe first token in every cell; maximum focal regression is 0 ms (limit 20). There are zero gains and zero losses by measured ID: 6/18 probe and 72/72 continuation arrivals on time per arm in the primary slice, 27/54 and 216/216 across the grid. There are no rejections, decode-capacity failures, newly incomplete IDs, or missing TTFT/TPOT metrics. Every neighbor completes with 374 qualifying gaps; largest p95 and max regressions are 2.111 and 2.238 ms (limits 5 and 25 ms).
- **No fallback**, symmetric or asymmetric, occurs across 270 scored arrivals per arm. Projected work totals 27,413 vs. 104,907 phases (longest vs. budgeted), with maxima of 460 vs. 2,054, below the shared per-arrival cap of 4,096. These are phase counts, not CPU time. The registered menu-only verdict is **useful on this grid**; no claim about overhead or untouched traces follows.

## Reproduce and inspect

From the repository root with the pinned toolchain; no traces or prior local audit are required. As an internal comparison check, the command also regenerates the source-queue forced-cut reference and forced branches in memory without writing a separate forced-cut audit. It verifies the pinned inputs, the setup witness, and full longest-arm parity with the forced reference before publishing. Use one writer per destination. The pending file is renamed only on success, preserving a previous audit on failure.

```sh
(
  out=target/overlap-source-v1/paired
  mkdir -p "$out" || exit 1
  if [ -d "$out/audit.json" ]; then
    printf '%s\n' "$out/audit.json is a directory" >&2
    exit 1
  fi
  pending=$(mktemp "$out/.audit.XXXXXX") || exit 1
  trap 'rm -f "$pending"' EXIT
  cargo run --release --locked --example check_overlap -- --source-paired > "$pending" &&
    mv -f "$pending" "$out/audit.json"
)
```

Optional figure regeneration check (with Python ≥ 3.11; `experiments/scripts/render_figures.py` reads `overlap-source-paired.json` from `--audit-cache`, defaulting to `target/audit-cache`, and writes to the positional output directory, defaulting to `experiments/figures`):

```sh
(
  set -eu
  tmp=$(mktemp -d target/overlap-source-v1/paired/fig.XXXXXX)
  trap 'rm -rf "$tmp"' EXIT
  mkdir -p "$tmp/cache"
  cp target/overlap-source-v1/paired/audit.json "$tmp/cache/overlap-source-paired.json"
  python3 experiments/scripts/render_figures.py "$tmp/figures" \
    --audit-cache "$tmp/cache" --figure overlap-source-paired-tradeoffs.svg
  cmp "$tmp/figures/overlap-source-paired-tradeoffs.svg" \
    experiments/figures/overlap-source-paired-tradeoffs.svg
)
```

The deterministic audit (~6 MiB) contains all 108 policy runs, their ordered events, per-ID ledgers, forecast tables, and projected work/fallback logs. `probe_alternatives` joins the shared-view forecasts to all 14 forced branches from the source-queue forced-cut study; `forced_ttft_change_for_chosen_placements_ns` holds the same-continuation contrast, while `replay.probe_ttft_change_ns` is the actual paired outcome. `*_selected_transfers` contains new bytes and joined batches seen when placing a request; actual receipts are counted from `BlockReceived` events through drain. Missing metrics and out-of-menu predictions are `null`, not zero. The command does not write to the primary, v1 follow-up, prior destination-overlap, or source-forced output.

Compare the complete original-ID paired cells directly to the destination-overlap paired-policy study without publishing to the prior output root:

```sh
cargo run --release --locked --example check_overlap -- --paired | python3 -c '
import json, sys
old = json.load(sys.stdin)["cells"]
with open("target/overlap-source-v1/paired/audit.json") as f:
    new = [c["replay"] for c in json.load(f)["cells"] if c["source_level"] == "original"]
assert len(old) == 18 and old == new
print("18 exact destination-overlap baseline cells")
'
```
