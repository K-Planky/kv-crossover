# Experiments Guide

This directory holds the frozen preregistration protocols, audited reports, deterministic SVG figures, and verification scripts for `kv-crossover`. Every experiment runs deterministically on a laptop without a GPU, and every report separates synthetic fixtures, forced counterfactuals, paired trace replays, designed A100 grids, and wall-clock CPU benchmarks.

## Study Storyline

```mermaid
flowchart LR
    Stage1["1. Primary Study & Controls (paper.toml)"] --> Stage2["2. Held-Out Trace Follow-Ups (followup-v1.toml)"]
    Stage2 --> Stage3["3. Designed A100 Crossovers (overlap-v1 & overlap-source-v1)"]
    Stage3 --> Stage4["4. Rehearsal, Figures & Interactive Demo"]
```

### 1. Primary Study, Controls, and Case Inspection

Governed by [`paper.toml`](paper.toml) on two single-A100 workers (`48 GiB` KV each, `12.5 GiB/s` shared link) and the qualified `<= 8,192`-token Mooncake FAST '25 subset ([hardware qualification](../profiles/qualification.md)):

| Report | Scope and key outcome |
| --- | --- |
| [`primary-results.md`](primary-results.md) | Synthetic `768 MiB` crossover (`12/56` CSV-selected actions change away from transfer under one independent competing copy: `7` outright flips [`3` wait, `4` recompute] plus `5` shifts into exact ties [`3 W/T`, `2 W/R`]), frozen `0.5x-4x` load sweep (`0.000 req/s` aware-minus-nominal across all `24` paired windows), and the post-selected Request 1076 burst where a `20.749 s` serial backlog estimate hides `10 ms` of extra link delay. |
| [`boundary.md`](boundary.md) | Single-condition `1x` trace controls (unique prefixes, `16x` bandwidth, `100 ms` delayed telemetry; `0` nominal-vs-aware ledger diffs in every condition) plus isolated Vidur A100 compute-by-bandwidth analytic sensitivity (`0.5x-2x`). |
| [`inspect-1076.md`](inspect-1076.md) | Same-state forced counterfactuals on Tool/agent Request 1076 (`A/12`, `A/13`, `A/14`, `B/14`) under nominal continuation. Waiting on B (`1,662.062 ms`) beats the nominal winner `A/14` (`4,466.450 ms`) by `2,804.388 ms`, yet all four miss `1,000 ms` TTFT and leave the measured cohort unchanged at `133/325` on time. |

### 2. Held-Out Trace Follow-Ups (1x Qualified A100 Subset)

Governed by [`followup-v1.toml`](followup-v1.toml) and [`followup-v1.md`](followup-v1.md) across `26` held-out `60 s` cohorts (`1,560` measured seconds per trace; `2,920` Conversation and `8,238` Tool/agent arrivals):

| Report | Scope and key outcome |
| --- | --- |
| [`replication-results.md`](replication-results.md) | `104` reset runs and `4` continuous runs comparing the original serial, longest-prefix policies (`nominal` vs. `aware`). Zero placement divergence across all `104` paired blocks (`0.000 req/s` delta); continuous replay sees `98` (Conversation) and `87` (Tool/agent) independent overlaps, with `0` exposed TTFT predictions and `0` winner flips. |
| [`trace-matrix-results.md`](trace-matrix-results.md) | Full `2 x 2 x 2` continuous factorial (`16` runs) crossing menu (`longest` / `budgeted`), compute forecast (`serial` / `scheduler-aware`), and link forecast (`nominal` / `aware`). Scheduler-aware compute cuts same-action median absolute TTFT error from `9,298.0` to `15.5 ms` (Conversation) and `14,469.5` to `126.2 ms` (Tool/agent) and yields `+0.049` / `+0.046 req/s` at fixed longest menu (still below `+0.1 req/s`). Budgeted partial cuts net `+1` / `+8` on-time requests while saving `2.375` / `6.188 GiB` in cohorts; link forecasting has `0` net effect. |
| [`placement-regret-results.md`](placement-regret-results.md) | Registered forced counterfactuals on `6` reset-block arrivals (first eligible arrival in blocks `1`, `11`, and `21` per trace). All `8` policy variants rank workers identically; nominal incurs `0 ms` regret in `4/6` cases (`3.885 ms` and `86.881 ms` in the other two), and faster focal TTFT can still lose downstream cohort goodput (`-10` net in Tool/agent block 21). |
| [`scoring-results.md`](scoring-results.md) | Single-threaded laptop wall-clock CPU microbenchmark of all `12` scorers on fixed `RouterView` tapes (`2,920` / `8,238` views), kept strictly separate from simulated time. Scheduler projection costs `10-11x` serial median (`2.9-5.5 µs` vs. `0.25-0.56 µs`) and `14-19x` p95 (`10.3-18.6 µs`). |

![Continuous trace contention funnel and same-action TTFT calibration error](figures/trace-funnel-calibration.svg)

*Panel A tracks the continuous held-out replication contention funnel (`98` / `87` independent overlaps, `0` exposed, `0` flips); Panel B shows how scheduler-aware projection reduces same-action TTFT error on those same cohorts.*

### 3. Designed A100 Grids and Partial-Copy Crossovers

Synthetic A100-timed scenarios isolating link traffic, destination busy overlap, and source queue pressure (distinct from Mooncake trace prevalence):

| Report | Scope and key outcome |
| --- | --- |
| [`designed-results.md`](designed-results.md) | `288`-run contention policy atlas (`4` link rates x `3` traffic arms x `3` family orderings x `8` policies; [`followup-v1.toml`](followup-v1.toml)). Zero strict interior cuts across `2,592` measured decisions; all `144` budgeted-vs-longest pairs tie. |
| [`overlap-forced-results.md`](overlap-forced-results.md) | Destination-overlap forced cuts (`18` cells, `252` branches; [`overlap-v1.toml`](overlap-v1.toml)). Overlapping copies with Worker B's busy phase yields `4` B-only interior wins (`>= 20 ms` faster than `B/0` and `B/12`), yet `A/12` remains faster in every cell (`0` global wins). |
| [`overlap-paired-results.md`](overlap-paired-results.md) | Destination-overlap closed-loop paired policies (`36` runs). Verdict: **not useful on this grid** (`90/90` identical placements across all `18` cells; `81/90` on time, `1.800 req/s`). |
| [`overlap-source-forced-results.md`](overlap-source-forced-results.md) | Source-queue forced cuts (`54` cells, `756` branches; [`overlap-source-v1.toml`](overlap-source-v1.toml)). Adding real precursor work on Worker A (`+460.7 ms`, `+920.7 ms`) turns those partial-overlap cases into `7` global interior wins across both workers (`95.5-317.7 ms` faster than all three endpoints), all inside the `18` elevated-`some` cells, though all `7` still miss `1,000 ms` TTFT. |
| [`overlap-source-paired-results.md`](overlap-source-paired-results.md) | Source-queue closed-loop paired policies (`108` runs). Verdict: **useful on this grid** (not as a goodput gain): budgeted routing captures all `7/7` wins, changing mean focal TTFT by `-76.743 ms` and drain traffic by `-78.222 MiB/cell` on elevated `some` (`-1,408 MiB` grid-wide) while passing all full-grid guards. On-time goodput stays tied at `243/270` (`1.800 req/s`). |

### 4. Rehearsal, Figures, and Verification Scripts

- [`rehearsal.md`](rehearsal.md): Full laptop rebuild sequence, byte-identity checks for all figures and the standalone interactive demo, verification test commands, historical timing notes, and the five-minute presentation walkthrough.
- [`../demo/README.md`](../demo/README.md): Single-page offline interactive demo (`../demo/index.html`) synthesizing all studies above.

---

## Plain-Language Guide to the Frozen Preregistration Protocols

The configuration manifests ([`paper.toml`](paper.toml), [`followup-v1.toml`](followup-v1.toml), [`overlap-v1.toml`](overlap-v1.toml), [`overlap-source-v1.toml`](overlap-source-v1.toml)) and prose registrations ([`followup-v1.md`](followup-v1.md), [`overlap-v1.md`](overlap-v1.md), [`overlap-source-v1.md`](overlap-source-v1.md)) are preserved **byte-for-byte intact** from their original registration commits. All four TOMLs plus `overlap-v1.md` and `overlap-source-v1.md` are SHA-256 verified by the simulator before executing, so they must never be edited in place and therefore retain their historical milestone headings. Use the map below to navigate their sections directly:

| Frozen file | Plain-language section map (preserving exact frozen anchors) | Outcome reports |
| --- | --- | --- |
| [`paper.toml`](paper.toml) | Pinned worker hardware, `768 MiB` crossover grid, primary `0.5x-4x` trace protocol, latency targets, Vidur A100 digest, and Mooncake FAST '25 trace digests. | [`primary-results.md`](primary-results.md), [`boundary.md`](boundary.md), [`inspect-1076.md`](inspect-1076.md) |
| [`followup-v1.toml`](followup-v1.toml) & [`followup-v1.md`](followup-v1.md) | [Held-out replication and 26 source-time blocks](followup-v1.md#replication-and-source-time-boundaries-s18); [copy menu, scheduler-aware compute, and link forecast specifications](followup-v1.md#routing-changes-s21s25); [designed contention workload and traffic grid](followup-v1.md#designed-workload-and-traffic-grid-s26s27); [continuous 2x2x2 trace matrix, placement-regret sampling, and scoring benchmark rules](followup-v1.md#continuous-trace-matrix-and-interventions-s28s29). | [`replication-results.md`](replication-results.md), [`designed-results.md`](designed-results.md), [`trace-matrix-results.md`](trace-matrix-results.md), [`placement-regret-results.md`](placement-regret-results.md), [`scoring-results.md`](scoring-results.md) |
| [`overlap-v1.toml`](overlap-v1.toml) & [`overlap-v1.md`](overlap-v1.md) | [Destination-overlap feed, link-rate grid, and setup witness](overlap-v1.md#feed-and-grid); [forced-cut branch rules and 20 ms practical threshold](overlap-v1.md#s34-forced-branches-and-reference); [closed-loop paired-policy benefit paths and full-grid safety guards](overlap-v1.md#s35-paired-policy-verdict-regardless-of-s34s-winner). | [`overlap-forced-results.md`](overlap-forced-results.md), [`overlap-paired-results.md`](overlap-paired-results.md) |
| [`overlap-source-v1.toml`](overlap-source-v1.toml) & [`overlap-source-v1.md`](overlap-source-v1.md) | [Sealed source-queue precursor ladder (`original`, `two_fifths`, `four_fifths`) and setup witness](overlap-source-v1.md#sealed-inputs-and-matched-controls), followed by the frozen forced-cut and paired-policy verdict specifications inside [`overlap-source-v1.md`](overlap-source-v1.md). | [`overlap-source-forced-results.md`](overlap-source-forced-results.md), [`overlap-source-paired-results.md`](overlap-source-paired-results.md) |

---

## Checked-In Figures (`figures/`)

All 10 deterministic SVG figures in `experiments/figures/` are generated from verified simulator outputs or pinned repository inputs (no manual edits) and checked by [`scripts/test_figures.py`](scripts/test_figures.py):

| Figure | Evidence type | Generated by | Embedded in |
| --- | --- | --- | --- |
| [`figures/kv-routing-overview.svg`](figures/kv-routing-overview.svg) | Conceptual architecture diagram | [`scripts/render_figures.py`](scripts/render_figures.py) | [`../README.md`](../README.md), [`../ARCHITECTURE.md`](../ARCHITECTURE.md) |
| [`figures/a100-qualification.svg`](figures/a100-qualification.svg) | Trace qualification audit | [`scripts/render_figures.py`](scripts/render_figures.py) | [`../profiles/qualification.md`](../profiles/qualification.md) |
| [`figures/crossover-summary.svg`](figures/crossover-summary.svg) | Synthetic `768 MiB` crossover | [`scripts/render_figures.py`](scripts/render_figures.py) | [`../README.md`](../README.md), [`primary-results.md`](primary-results.md) |
| [`figures/replication-deltas.svg`](figures/replication-deltas.svg) | Paired held-out trace replay | [`scripts/replication.py`](scripts/replication.py) (`paired-deltas.svg`) | [`replication-results.md`](replication-results.md) |
| [`figures/trace-funnel-calibration.svg`](figures/trace-funnel-calibration.svg) | Paired trace funnel & calibration | [`scripts/render_figures.py`](scripts/render_figures.py) | [`README.md`](README.md), [`replication-results.md`](replication-results.md) |
| [`figures/trace-matrix-contrasts.svg`](figures/trace-matrix-contrasts.svg) | Paired continuous trace matrix | [`scripts/trace_matrix.py`](scripts/trace_matrix.py) (`pooled-contrasts.svg`) | [`trace-matrix-results.md`](trace-matrix-results.md) |
| [`figures/designed-atlas.svg`](figures/designed-atlas.svg) | Designed A100 policy grid | [`scripts/designed_atlas.py`](scripts/designed_atlas.py) (`atlas.svg`) | [`designed-results.md`](designed-results.md) |
| [`figures/overlap-forced-boundary.svg`](figures/overlap-forced-boundary.svg) | Designed A100 forced cuts | [`scripts/render_figures.py`](scripts/render_figures.py) | [`overlap-forced-results.md`](overlap-forced-results.md) |
| [`figures/overlap-source-forced-boundary.svg`](figures/overlap-source-forced-boundary.svg) | Designed A100 forced cuts | [`scripts/render_figures.py`](scripts/render_figures.py) | [`overlap-source-forced-results.md`](overlap-source-forced-results.md) |
| [`figures/overlap-source-paired-tradeoffs.svg`](figures/overlap-source-paired-tradeoffs.svg) | Designed A100 paired policies | [`scripts/render_figures.py`](scripts/render_figures.py) | [`overlap-source-paired-results.md`](overlap-source-paired-results.md) |

## Audit and Figure Scripts (`scripts/`)

All Python scripts use Python 3.11+ with the standard library only:

- **Primary checkers:** [`check_comparison.py`](scripts/check_comparison.py) (reconciles all `96` primary ledgers and deltas), [`check_burst.py`](scripts/check_burst.py) (reconciles Request 1076 burst scores and events), [`check_boundary.py`](scripts/check_boundary.py) (reconciles `1x` boundary controls and Vidur A100 analytic sensitivity).
- **Follow-up reporters:** [`designed_atlas.py`](scripts/designed_atlas.py), [`replication.py`](scripts/replication.py), [`trace_matrix.py`](scripts/trace_matrix.py).
- **Shared figure renderer:** [`render_figures.py`](scripts/render_figures.py) (renders `7` checked-in SVGs from `--audit-cache`, defaulting to `target/audit-cache`, plus repository inputs).
- **Unit tests (`13` tests):** [`test_figures.py`](scripts/test_figures.py), [`test_replication.py`](scripts/test_replication.py), [`test_trace_matrix.py`](scripts/test_trace_matrix.py) (`python3 -m unittest discover -s experiments/scripts -p 'test_*.py'`).

---

## Quick Commands by Study

Run from the repository root. Every study writes to an isolated destination under `target/` so reruns never clobber `target/paper/` or another experiment. See each linked report or [`rehearsal.md`](rehearsal.md) for atomic `.pending` staging and reconciliation commands.

| Study | Command (from repository root) | Output root |
| --- | --- | --- |
| Primary reproduction | `cargo run --release --locked -- reproduce --config experiments/paper.toml` | `target/paper/` |
| Request 1076 inspection | `cargo run --release --locked -- inspect --config experiments/paper.toml --trace toolagent --window-start-ms 120000 --load 1 --policy nominal --request-id 1076` | `target/inspect-1076.json` |
| Follow-up registration gates | `cargo run --release --locked -- check-followup --config experiments/followup-v1.toml` and `check-designed` | `target/followup-v1/` |
| Held-out replication | `cargo run --release --locked -- run-followup --config experiments/followup-v1.toml` + `experiments/scripts/replication.py` | `target/followup-v1/` |
| Continuous trace matrix | `cargo run --release --locked -- run-trace-matrix --config experiments/followup-v1.toml` + `experiments/scripts/trace_matrix.py` | `target/followup-v1/` |
| Designed policy atlas | `cargo run --release --locked -- run-designed --config experiments/followup-v1.toml` + `experiments/scripts/designed_atlas.py` | `target/followup-v1/` |
| Placement regret sample | `cargo run --release --locked -- run-placement-regret --config experiments/followup-v1.toml` | `target/followup-v1/` |
| Laptop scoring benchmark | `cargo run --release --locked -- bench-scoring --config experiments/followup-v1.toml` | `target/scoring/` |
| Destination-overlap study | `cargo run --release --locked --example check_overlap` (setup), `-- --forced`, `-- --paired` | `target/overlap-v1/` |
| Source-queue overlap study | `cargo run --release --locked --example check_overlap_source` (setup); `check_overlap -- --source-forced`, `-- --source-paired` | `target/overlap-source-v1/` |
| Interactive demo bundle | `python3 demo/build.py target/demo` | `target/demo/` |
