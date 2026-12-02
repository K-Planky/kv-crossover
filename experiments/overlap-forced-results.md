# Destination overlap: forced-cut results

> **Summary (Forced placements on designed A100 grid, not a closed-loop policy result or trace prevalence estimate):** In **4 of 18 designed cells**, the fastest strict interior cut on B beat both B endpoints (`B/0` and `B/12`) by at least 20 ms. All four had partial overlap (`some`), while five other partial-overlap cells favored `B/12`. **No interior cut was fastest across both workers (0 of 18 global wins):** in all four B-only interior wins, local reuse `A/12` was still faster (1,193.237 ms with 0 MiB transferred).

This report documents forced probe placements under the [frozen continuation](overlap-v1.md#s34-forced-branches-and-reference) ([`overlap-v1.toml`](overlap-v1.toml)). It is step 1 of the four-part overlap study:

1. **Here (destination-overlap forced cuts):** overlapping transfers with Worker B's busy phase creates 4 B-only interior wins, yet `A/12` remains faster in every one (0 global wins).
2. **[Destination-overlap paired policies](overlap-paired-results.md):** because `A/12` stays faster, budgeted and longest-only menus tie on all 18 cells (verdict: not useful on this grid).
3. **[Source-queue forced cuts](overlap-source-forced-results.md):** adding real precursor work on Worker A slows `A/12`, turning 7 of 54 cells into global interior wins across both workers.
4. **[Source-queue paired policies](overlap-source-paired-results.md):** budgeted routing captures all 7 global wins on the elevated `some` slice (verdict: useful on this grid, without changing on-time goodput).

## All cells

`A/12` is local reuse of 12 blocks; `B/12` copies all 12. Coverage counts positive B cuts whose *own* batch was completely visible by the zero-copy B reference busy end. Gain is endpoint TTFT minus best interior TTFT; positive means the interior was faster. Bold gains passed the registered ≥20 ms test against **each** B endpoint; the last column independently ranks both workers.

| B setup tokens | Link (GiB/s) | Coverage (of 12) | Best strict interior B cut | Gain vs B/0 (ms) | Gain vs B/12 (ms) | Fastest across both (TTFT, ms) |
| ---: | ---: | :--- | ---: | ---: | ---: | :--- |
| 128 | 0.375 | none (0) | 1 | −44.658 | +585.273 | A/12 (1193.237) |
| 128 | 0.5 | none (0) | 1 | −1.576 | +247.557 | A/12 (1193.237) |
| 128 | 0.625 | none (0) | 11 | +157.488 | −9.431 | A/12 (1193.237) |
| 128 | 0.875 | none (0) | 11 | +469.835 | −41.743 | B/12 (952.026) |
| 128 | 1.25 | none (0) | 11 | +706.788 | −63.284 | B/12 (693.532) |
| 128 | 12.5 | some (4) | 11 | +1202.232 | −106.367 | B/12 (155.006) |
| 1,536 | 0.375 | some (1) | **2** | **+205.052** | **+533.367** | A/12 (1193.237) |
| 1,536 | 0.5 | some (2) | **3** | **+272.013** | **+219.530** | A/12 (1193.237) |
| 1,536 | 0.625 | some (3) | 11 | +448.294 | −20.202 | A/12 (1193.237) |
| 1,536 | 0.875 | some (4) | 11 | +771.412 | −41.743 | B/12 (950.340) |
| 1,536 | 1.25 | some (6) | 11 | +997.591 | −74.055 | B/12 (691.849) |
| 1,536 | 12.5 | all (12) | 11 | +1234.544 | −117.137 | B/12 (411.814) |
| 4,096 | 0.375 | some (5) | **5** | **+550.493** | **+317.679** | A/12 (1193.237) |
| 4,096 | 0.5 | some (7) | **7** | **+775.329** | **+162.025** | A/12 (1193.237) |
| 4,096 | 0.625 | some (8) | 11 | +1019.876 | −9.431 | A/12 (1193.237) |
| 4,096 | 0.875 | all (12) | 11 | +1235.285 | −117.137 | B/12 (974.207) |
| 4,096 | 1.25 | all (12) | 11 | +1235.285 | −117.137 | B/12 (974.207) |
| 4,096 | 12.5 | all (12) | 11 | +1234.544 | −117.137 | B/12 (974.207) |

The setup-only and executed receipt coverage agree in all 216 positive branches (5 `none`, 9 `some`, 4 `all` cells). `B/0` won on B in two cells, interior cuts in four, and `B/12` in twelve. The reference chose the globally fastest placement in all 18 cells. No first-token ties, missing tokens, rejections, decode-capacity failures, or scoring fallbacks occurred. The largest phase count in a scored arrival was 409 of the shared cap of 4,096.

## Work through the boundary: 1,536 tokens at 0.5 GiB/s

![Probe TTFT by forced cut for the boundary cell: B is fastest at 3 blocks, but A is faster.](figures/overlap-forced-boundary.svg)

At B, IDs 3 and 5 finish a joint decode at **5322.929683 ms** (ID 5's only token). This zero-copy reference busy end is shared by B's cut branches; it is not their actual dispatch time. At this rate each block takes 125 ms on an idle link. The first two cuts arrive by the marker; the third block's batch does not. Readiness for `B/0` is the arrival tick (nothing to copy). For `B/2`, `B/3`, and `B/4`, the last required block arrived at 5250, 5375, and 5500 ms respectively, with all blocks in each batch published together.

| B cut | Blocks ready (ms) | First prefill dispatch (ms) | Probe prefill (chunks / ms) | Interleaved ID 3 solo decode (turns / ms) | First token (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 2 | 5250.000000 | 5322.929683 | 43 / 761.149191 | 42 / 452.364990 | 6547.671925 |
| 3 | 5375.000000 | 5376.782658 | 39 / 694.188290 | 38 / 409.282610 | 6491.481619 |
| 4 | 5500.000000 | 5506.029798 | 35 / 625.408339 | 34 / 366.200230 | 6508.866428 |

All three rows finish with an 11.228061 ms decode of IDs 3 and 6. Dispatch is recovered from each first prefill completion minus its pinned A100 chunk duration. From `2 → 3`, dispatch moves **53.852975 ms** later: 52.070317 ms of exposed copy and 1.782658 ms finishing a decode phase. Four fewer prefill chunks save 66.960901 ms and four fewer interleaved solo decodes save 43.082380 ms. Thus the first token is **56.190306 ms earlier**, despite missing the busy marker. From `3 → 4`, dispatch moves **129.247140 ms** later, against 68.779951 + 43.082380 ms saved, so the token is **17.384809 ms later**. Neither adjacent transition changes the first-token batch or lets another prefill pass the probe.

Do not apply that clean trade-off to every adjacent pair. For example, `B/12` in this cell receives its blocks at 6500 ms but dispatches at 6621.846232 ms: ID 8 prefills ahead of it, and the first-token batch is `[3, 8, 6]`, not `[3, 6]`. The audit splits each signed adjacent TTFT change into dispatch change plus disjoint service components. Dispatch is further split into exposed time beyond the B busy end and time after both work and blocks are ready. These are timeline identities, not causal estimates with the queue held fixed. `other_prefill_ids_after_busy_before_dispatch` and the decode breakdown identify cases where that simpler attribution does not apply.

`B/3` receives **192 MiB** versus `B/12`'s **768 MiB**; `A/12` gets its first token at 6193.236661 ms with no copy. Forcing `B/3` instead of `A/12` in this cell raises ID 3's p95 gap from 26.400 to 28.511 ms and its max from 27.691 to 29.929 ms. IDs 7–10 all remain on time, but their TTFT changes are −31.388, +7.129, −7.090, and +5.616 ms respectively.

Across all branches, each focal copy accounts for 64 MiB per block. Drain bytes matched focal bytes except in two branches, where continuation ID 10 transferred one unrelated block to A (`B/1` with a 128-token setup and `B/0` with a 4,096-token setup, both at 12.5 GiB/s). All 1,008 continuation outcomes were on time in both the forced and respective reference runs. Relative to those references, neighbor p95 shifts range from −15.172 to +17.777 ms and max shifts from −2.399 to +2.428 ms. These are consequences of interventions, not the registered paired-policy guards or an estimate of router benefit.

## Reproduce and inspect

From the repository root (pinned Rust toolchain, no trace inputs needed):

```sh
# Setup-only control: no probe service or cut outcomes.
cargo run --release --locked --example check_overlap

# All 18 untouched references and 252 forced branches, including B/0 and A/12.
(
  set -eu
  out=target/overlap-v1/forced
  mkdir -p "$out"
  pending=$(mktemp "$out/.audit.XXXXXX")
  trap 'rm -f "$pending"' EXIT
  cargo run --release --locked --example check_overlap -- --forced > "$pending"
  mv -f "$pending" "$out/audit.json"
)
```

`audit.json` is buffered until the grid passes verification; the command publishes it by rename only on success. No writes to `target/paper/` or `target/followup-v1/`. Reruns produce identical bytes. The example checks the sealed registration, protocol prose, paper config, and A100 table before replaying. `--forced` changes **only** the probe's placement in each branch; IDs 7–10 go back to longest / scheduler-aware / contention-aware on that branch's own state. At each probe, all 14 branches matched the untouched reference's pre-decision events and full router view. Forcing its choice also matched the entire ledger, events, and continuation decisions in every cell.

Optional figure regeneration check (with Python ≥ 3.11; `experiments/scripts/render_figures.py` reads `overlap-forced.json` from `--audit-cache`, defaulting to `target/audit-cache`, and writes to the positional output directory, defaulting to `experiments/figures`):

```sh
(
  set -eu
  tmp=$(mktemp -d target/overlap-v1/forced/fig.XXXXXX)
  trap 'rm -rf "$tmp"' EXIT
  mkdir -p "$tmp/cache"
  cp target/overlap-v1/forced/audit.json "$tmp/cache/overlap-forced.json"
  python3 experiments/scripts/render_figures.py "$tmp/figures" \
    --audit-cache "$tmp/cache" --figure overlap-forced-boundary.svg
  cmp "$tmp/figures/overlap-forced-boundary.svg" experiments/figures/overlap-forced-boundary.svg
)
```

The JSON keeps all 14 branches in each cell. `run.events` is the ordered `[tick_ns, event]` stream, with `WorkDone` at completion (not dispatch) and one `BlockReceived` per physical block (`BlockId` is the ordered hash path). `run.ledger.rows` includes statuses, first and last token ticks, and emitted counts even for incomplete outcomes. `run.decisions` supplies the placement and total prefix (local or copied), plus projection work and fallback for every scored arrival. The forced probe and setup placements are not scored. `rank_by_ttft` uses competition ranks, preserving ties and leaving missing first tokens unranked. `outcomes_vs_reference` compares IDs 7–10 by arrival ID: positive TTFT change is slower, and the two on-time flags use the unchanged ledger rule. Each `neighbor_gaps` summary counts only ID 3 consecutive gaps with both endpoints at or after probe arrival, through drain.
