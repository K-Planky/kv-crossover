# KV Crossover Interactive Web Demo

Open [`index.html`](index.html) directly in any browser (`file://`). No web server, GPU, network access, CDN scripts, or external fonts are required. Every plotted value comes from verified simulator outputs, the pinned `profiles/a100.csv` timing table, verified Mooncake FAST '25 traces, and the attributed laptop scoring snapshot in [`../experiments/scoring-results.md`](../experiments/scoring-results.md).

If JavaScript is disabled or unavailable, `index.html` displays an embedded static fallback with inline comparison SVGs (`hand.svg` and `trace.svg`) and reconciled summary tables.

## Tour of the Six Views

Every panel carries a plain-language epistemic badge so synthetic fixtures, analytic models, post-selected counterfactuals, paired trace replays, designed A100 grids, and wall-clock CPU benchmarks are never conflated:

1. **Overview & Crossover (`#overview`)**: Executive takeaways, the `examples/mooncake-pair.jsonl` 12-block prefix reuse anatomy (`EXAMPLE PAIR`), the 768 MiB synthetic crossover map comparing Idle vs. 1 Independent Competing Copy with explicit raw-nanosecond ties and 12 CSV-winner changes: 7 outright flips (3 to Wait, 4 to Recompute) + 5 shifts into exact ties (3 W/T, 2 W/R, tie-broken to Wait) (`SYNTHETIC FIXTURE`), and the separate Vidur A100 analytic boundary explorer (`ANALYTIC MODEL`).
2. **Partial-Copy Challenge (`#hand-challenge`)**: Predict-before-reveal challenge (with a skip-and-explore option) on Request 3 (`SYNTHETIC FIXTURE · CONSTRUCTED COSTS`). Reveals the parallel-lane execution timeline (Worker B's 40 ms running phase ending at CLI-recorded neighbor ID 2 tick `+40.000 ms` in parallel with the shared link copy) and the U-shaped cut curve (`90/80/70/80/90 ms` observed vs. `91/81/71/80/90 ms` serial forecast).
3. **Request 1076 Microscope (`#trace-1076`)**: Predict-before-reveal counterfactual comparator on Tool/agent Request 1076 (`TRACE COUNTERFACTUAL · 1x A100`). Explicitly badges `A/13` as budgeted menu only and `A/14` as the nominal reference, contrasts serial forecasts (`20.77-21.57 s`) against forced observed TTFT (`1.66-4.60 s`), and provides a `-50 to +100 ms` decision zoom (distinct shapes for forecast readiness vs. `BlockReceived` receipts and Request 935 token ticks) paired with a `0-7 s` macro lifecycle view.
4. **Mooncake Trace Findings (`#traces`)**: Separate side-by-side panels for Conversation and Tool/agent (never pooled together) covering the primary `0.5x-4x` load sweep and `1x` boundary controls, the A100 8,192-token qualification scope limit (`14.95%` vs. `61.78%` unlimited-history reusable prefix tokens retained), the 26-block held-out replication (`0.000 req/s` across all 104 blocks) and 5-stage contention funnel, the continuous 2x2x2 policy matrix contrasts vs. `+0.1 req/s`, same-action TTFT calibration, the attributed wall-clock laptop scoring microbenchmark, and the 6 registered reset placement-regret cases.
5. **A100 Overlap & Source-Queue (`#overlap`)**: Interactive 54-cell Source-Queue Ladder (`DESIGNED A100 GRID`) with live 14-branch forced-cut curve (`B/0..B/12` vs. `A/12`), separate Forced Continuation vs. Independently Routed Paired Policy audit box, diverging trade-off chart for all 7 captured interior wins, and slice summaries (both 18-cell elevated-`some` primary slice and 54-cell full grid), plus a sub-view toggle for the 288-run Designed A100 Policy Atlas.
6. **Model & Reproduce (`#reproduce`)**: Conceptual simulator pipeline diagram (`CONCEPTUAL ARCHITECTURE`), copyable laptop reproduction commands, standalone client-side `Blob` downloads for `branches.csv`, `timeline.csv`, `hand.svg`, and `trace.svg`, honest scope limits, and the deterministic SHA-256 provenance manifest.

## At the Projector (1280x720 Walkthrough)

Use Tab, Shift+Tab, and Left/Right arrow keys on the top tab bar (or click any tab; URL hashes deep-link directly to views).

1. **Start on Tab 1 (`#overview`)**: Point to the 12 matching blocks (`6,144 tokens / 768 MiB`) in the Mooncake pair diagram, then click `100 ms / 12,800 MiB/s` in the 768 MiB crossover map to show Transfer jumping from `70 ms` idle to `130 ms` contested and flipping to Recompute (`100 ms`). Scroll briefly to the separate A100 analytic sensitivity matrix to show how compute and bandwidth scaling shift the boundary.
2. **Switch to Tab 2 (`#hand-challenge`)**: Keep results hidden, explain Worker B's `40 ms` remaining phase and `20 ms/block` link, and ask the audience to vote on `B/0` through `B/4`. Commit the guess to reveal `90/80/70/80/90 ms`, then click `B/2` and `B/3` on the U-shaped curve to show why two blocks fit completely behind B's busy phase while a third adds `20 ms` of copy wait to save only `10 ms` of prefill.
3. **Switch to Tab 3 (`#trace-1076`)**: Explain Request 1076's 12 vs. 14 resident blocks and Request 1061's simultaneous `128 MiB` B-bound copy. Reveal all four branches, then compare `A/14` (nominal reference) and `B/14` (fastest forced). In the `-50 to +100 ms` zoom on `A/14`, emphasize that hollow blue diamonds (`+10 / +20 ms`) are forecast readiness while filled teal triangles (`+20 ms` on A and B) are observed receipts, and point out that all four branches miss the `1,000 ms` TTFT target while leaving the measured cohort unchanged at `133/325` on time.
4. **Switch to Tab 4 (`#traces`)**: Keep **Side-by-Side: Both Traces** active so Conversation and Tool/agent denominators remain visibly distinct. Walk down from the flat `0.000 req/s` aware-minus-nominal deltas and 5-stage contention funnel (`98` / `87` independent overlaps, `0` exposed, `0` flips) to the 12-contrast matrix (scheduler-aware compute gives `+0.049 / +0.046 req/s`, menu widening nets `+1 / +8` requests, all below `+0.1 req/s`) and the `14.95%` conversation reusable-token retention caveat.
5. **Switch to Tab 5 (`#overlap`)**: Show the 7 highlighted teal interior wins in the 54-cell Source-Queue matrix. Inspect the default `four_fifths / 4,096 / 0.375 GiB/s` cell (`B/5`): point out how the forced curve dips `317.679 ms` below `B/12` and `337.835 ms` below `A/12`, while the Forced vs. Paired audit box separates forced continuation drain (`576 MiB`) from independent budgeted routing (`768 -> 512 MiB`) and notes that on-time goodput stays tied (`243/270`, `1.800 req/s`).

## Rebuild, Determinism & Tests

From the repository root with the pinned Rust toolchain and Python 3.11+ (standard library only):

```sh
# Full end-to-end live rebuild into a fresh bundle directory (never touches target/paper/):
python3 demo/build.py target/demo

# Full live rebuild that also populates a fresh verified audit cache in one command:
python3 demo/build.py target/demo --save-cache target/audit-cache

# Fast deterministic rebuild from a verified audit cache:
python3 demo/build.py target/demo-cached --from-cache target/audit-cache

# Reuse an existing complete primary directory during live collection:
python3 demo/build.py target/demo-reuse --paper-dir target/paper

# Atomically regenerate the tracked standalone demo/index.html from cache:
python3 demo/build.py --from-cache target/audit-cache --publish-showcase

# Run the 36-test unit, determinism, tamper-resistance, zero-em-dash, and reconciliation suite:
python3 -B -m unittest discover -s demo -p 'test_*.py' -v
```

Measured on the development laptop (warm release binaries already built):

- Full live rebuild (`python3 demo/build.py target/demo`): ~31 s wall time, runs `reproduce` in an isolated temporary scratch workspace so `target/paper/` is never created, modified, or rotated. Adding `--save-cache <fresh-dir>` atomically stages the verified `paper/` tree and all 10 standalone simulator outputs after every reconciler passes, populating a ready-to-reuse cache in one command.
- Cache rebuild (`--from-cache target/audit-cache`): ~6 s wall time.
- Standalone `demo/index.html` size: ~492 KiB (`504,206` bytes), verified byte-identical across independent cache builds and full live rebuilds.
- Verification suite: `36` tests in `demo/test_demo.py` (all passing, zero skipped), covering unit checks, showcase data reconciliation, cache determinism, `--save-cache` round-trip, and both layers of tamper rejection (including raw-byte LF-to-CR edits).
- Destination safety: `demo/build.py` refuses to overwrite an existing directory or symlink (for both bundle output and `--save-cache`) and stages every directory in a sibling temporary directory before atomic rename, so failed runs leave existing outputs untouched.
- Two-layer provenance & tamper-proof reconciliation:
  - **Layer 1 (every live or cached build):** Reconciles all 96 primary ledgers and 36 `1x` control ledgers against exact Mooncake source `output_length` and arrival ticks, recomputes every ledger-derivable summary column of `windows.csv` (including exact nearest-rank `p95_ttft_ns`, misses, action counts, and goodput) while verifying `run_bytes` transfer consistency and nominal/aware parity, reconciles `deltas.csv`, `pooled.csv`, and `crossover.csv`, and enforces full structural/arithmetic audits across `replication.json`, `trace-matrix.json`, `designed.json` (288 runs, `initial_state_sha256`, physical receipt blocks), `placement-regret.json` (recomputed `on_time`, TTFT, and regret), and `overlap-forced.json` / `overlap-source-forced.json` / `overlap-source-paired.json` (pinned `overlap-source-v1.toml` levels, `BlockReceived` drain bytes, ledger TTFT/TPOT/`on_time`, and shared/minimum menu forecasts).
  - **Layer 2 (reuse modes `--from-cache` and `--paper-dir`):** Verifies the simulator source/input fingerprint (`simulator_fingerprint`, excluding demo UI files) against the pinned manifest and checks the exact raw-byte SHA-256 of every reused artifact (including the deterministic `"paper"` tree SHA-256 over all 136 required CSVs plus `COMPLETE`, 137 files total, catching any alteration to `run_bytes` or newline bytes), rejecting any 1-byte modification or stale simulator mismatch immediately and directing the caller to run live. Both the deterministic source/input fingerprint (excluding timestamps, absolute paths, and `git HEAD`) and the verified artifact data digest are embedded in Tab 6, the footer, and exported CSVs.

## Live Q&A: Inspect Another Qualified Request

During Q&A, you can inspect any qualified source line in the same `1x` Tool/agent window (`120,000-180,000 ms`, e.g., Request `1061`) using the prebuilt release binary with an atomic write:

```sh
mkdir -p target/audit
target/release/kv-crossover inspect --config experiments/paper.toml \
  --trace toolagent --window-start-ms 120000 --load 1 --policy nominal \
  --request-id 1061 > target/audit/qa-1061.pending.json \
  && mv -f target/audit/qa-1061.pending.json target/audit/qa-1061.json
```

Only use the JSON after a zero exit status. Unknown, filtered, or out-of-window IDs fail explicitly rather than substituting an unmeasured branch or overwriting a prior file. This Q&A command writes a separate file and never modifies `demo/index.html`.

## Reading the Exported Audit Files

In directory bundle mode (`python3 demo/build.py target/demo`), the builder writes `index.html`, `hand.svg`, `trace.svg`, `branches.csv`, `timeline.csv`, `hand-measured.csv`, `hand-scores.csv`, and `inspect-1076.json`. Standalone `demo/index.html` visitors can also download `branches.csv`, `timeline.csv`, `hand.svg`, and `trace.svg` offline from Tab 6:

- `branches.csv`: one row per hand or Request 1076 branch, with total reusable prefix cut (including resident blocks), separate forecast and observed nanosecond columns, physical new bytes vs. logical joined bytes, whole-run drain bytes, and measured cohort on-time totals.
- `timeline.csv`: event and forecast-readiness ticks keyed by fixture, focal ID, worker, and cut; `offset_ns` is relative to focal arrival (negative for Request 935's pre-decision token).
- `revision` and `data_digest` columns in both CSVs carry the deterministic SHA-256 source fingerprint and verified artifact data digest matching the exhibit footer and Tab 6 manifest.
