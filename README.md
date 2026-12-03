# KV Crossover

A laptop-reproducible discrete-event study of KV-prefix routing across two
identical single-A100 workers running Llama 3 8B over one shared bidirectional
link. It measures when copying cached 512-token prefix blocks beats waiting in
a compute queue or recomputing cold, and evaluates whether tracking link
contention, projecting the scheduler, or offering partial prefix cuts improves
on-time goodput.

![KV-prefix routing overview](experiments/figures/kv-routing-overview.svg)

*Conceptual architecture diagram (not a replay trace): each prompt exposes
reusable 512-token prefix blocks and a local suffix; the router compares
waiting on a warm worker, recomputing cold, or copying a contiguous prefix over
the shared link.*

## Explore the Interactive Demo

Try the entire study in your browser (online or offline, with **no Rust
install or GPU**):

- **Try it live:** Visit **[kv.kplanky.dev](https://kv.kplanky.dev)** to open
  the hosted standalone demo directly in your browser.
- **Open offline:** Download or open [`demo/index.html`](demo/index.html)
  (`file://`, no web server or network access required). The same self-contained
  HTML file includes all six interactive sections on one scrolling page: the
  768 MiB crossover map and A100 sensitivity explorer, the predict-before-reveal
  partial-copy challenge, the Request 1076 counterfactual timeline zoom,
  Mooncake trace findings, the 54-cell A100 overlap grid, and offline CSV/SVG
  exports (plus an automatic static fallback if JavaScript is disabled).
- **Rebuild and verify from source:** Run `python3 demo/build.py target/demo`
  (`~31 s` warm live build from locked Rust binaries, isolated in a temporary
  workspace so `target/paper/` is untouched; add `--save-cache target/audit-cache`
  to save the complete verified audit cache for `~6 s` cached rebuilds and
  figure checks). See [`demo/README.md`](demo/README.md)
  for the six-section tour and `1280x720` projector walkthrough.

## Key Findings at a Glance

Each row labels its evidence type so synthetic fixtures, paired trace replays,
designed A100 grids, and laptop CPU timings stay distinct:

| Study | Evidence type | Key finding | Report |
| --- | --- | --- | --- |
| **768 MiB crossover grid** | Synthetic fixture | At `12.5 GiB/s` (`12,800 MiB/s`) and `100 ms` Worker A backlog, one independent competing copy slows transfer from `70` to `130 ms`, flipping the winner to cold recompute (`100 ms`); `12/56` CSV-selected actions change away from transfer (`7` outright flips: `3` wait, `4` recompute; `5` shifts into exact ties: `3 W/T`, `2 W/R`, resolved to wait). | [primary-results.md](experiments/primary-results.md) |
| **Mooncake primary & held-out traces** | Paired trace replay (`12.5 GiB/s`) | Contention-aware and nominal link tracking tied with `0.000 req/s` delta across all `24` primary windows and all `104` held-out blocks. Under continuous replay, `0/98` (Conversation) and `0/87` (Tool/agent) independent overlaps changed predicted TTFT after `max(backlog, ready)`. | [primary-results.md](experiments/primary-results.md), [replication-results.md](experiments/replication-results.md) |
| **Continuous 2x2x2 policy matrix** | Paired trace replay (`1,560 s`/trace) | Scheduler-aware compute projection cut same-action median absolute TTFT error from `9,298.0` to `15.5 ms` (Conversation) and `14,469.5` to `126.2 ms` (Tool/agent), driving the largest goodput gain (`+0.049` / `+0.046 req/s` at fixed longest menu, still below `+0.1 req/s`). Budgeted partial cuts netted `+1` / `+8` on-time requests while saving `2.375` / `6.188 GiB` in cohorts; link forecasting had `0` net effect. | [trace-matrix-results.md](experiments/trace-matrix-results.md) |
| **Laptop scoring cost** | Wall-clock CPU microbenchmark | On fixed snapshots (separate from simulated event-clock time), scheduler projection costs `10-11x` serial median (`2.9-5.5 µs` vs. `0.25-0.56 µs`) and `14-19x` p95 (`10.3-18.6 µs`). | [scoring-results.md](experiments/scoring-results.md) |
| **A100 source-queue crossover** | Designed A100 grid (`54` cells) | Adding real precursor work on A (`+460.7 ms`, `+920.7 ms`) creates `7/18` elevated-`some` cells where a partial copy beats all three endpoints (`A/12`, `B/0`, `B/12`) by `95.5-317.7 ms`. Budgeted routing captures all `7` (`-76.7 ms` mean focal TTFT, `-78.2 MiB/cell` drain traffic), yet all `7` still miss `1,000 ms` TTFT so on-time goodput stays tied at `243/270` (`1.800 req/s`). | [overlap-source-paired-results.md](experiments/overlap-source-paired-results.md) |

![Forced-action crossover: idle link vs one competing copy](experiments/figures/crossover-summary.svg)

> **Scope note:** All trace replays model two identical single-A100 workers
> running Llama 3 8B (`48 GiB` KV cache each, `input + output <= 8,192`
> tokens). Under the unlimited-history audit, this qualified subset retains
> `53.70%` of Conversation requests (`14.95%` of reusable prefix tokens) and
> `77.63%` of Tool/agent requests (`61.78%` of reusable prefix tokens), so it
> cannot measure how omitted long-context prompts would contend; see
> [`profiles/qualification.md`](profiles/qualification.md).

## Primary Protocol and Window Conventions

Frozen in [`experiments/paper.toml`](experiments/paper.toml) before comparing
policies (deterministic event-clock replay, no RNG seeds):

| Parameter | Frozen convention |
| --- | --- |
| **Latency targets** | `TTFT <= 1,000 ms` and `TPOT <= 100 ms` (mean inter-token gap when `emitted >= 2`); equality passes and incomplete responses count as misses. |
| **Useful-gain scale** | `+0.1 on-time requests/s`, pooled within each trace as `summed on-time count / summed scaled measurement seconds`, alongside every individual window delta. |
| **Source windows** | Three fixed `60 s` windows (`[30, 90)`, `[120, 180)`, `[210, 270)` s), each started from empty state with `30 s` preceding warm-up and `30 s` follow-up plus full drain. |
| **Load scaling** | Offered-load multipliers `0.5x`, `1x`, `2x`, and `4x` divide all replay-relative arrival and window boundaries by the multiplier. |
| **Information boundary** | Routers see only snapshot cache, queue, active transfer, and completed-output history, never recorded output lengths or future arrivals. |

Full primary tables, atomic publish rules, and the Request 1076 burst
walkthrough are in [`experiments/primary-results.md`](experiments/primary-results.md);
simulator mechanics and forecasting formulas are in
[`ARCHITECTURE.md`](ARCHITECTURE.md).

## Quick Start (Laptop Only, No GPU)

**Prerequisites:** Pinned Rust `1.99.0` toolchain via
[rustup](https://rustup.rs/) (`rust-toolchain.toml`), a native linker, and
Python 3.11+ (standard library only). Pinned Mooncake FAST '25 traces
(`data/mooncake/`) and the Vidur A100 timing table (`profiles/a100.csv`) are
included in the repository.

**1. Prefix matcher smoke check** (verifies `12` matching `512`-token blocks):

```sh
cargo run --locked -- prefix examples/mooncake-pair.jsonl
# Expected: reusable_tokens=6144 local_tokens=328
```

**2. Reproduce the primary study and reconcile all 96 ledgers and controls**
(`~1 s` replay once compiled):

```sh
cargo run --release --locked -- reproduce --config experiments/paper.toml
python3 experiments/scripts/check_comparison.py
python3 experiments/scripts/check_burst.py
python3 experiments/scripts/check_boundary.py
```

**3. Rebuild the standalone interactive demo** (isolated from `target/paper/`):

```sh
python3 demo/build.py target/demo
```

**4. Run the full Rust (`72` tests) and Python (`13` script + `36` demo tests)
verification suites:**

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
python3 -m unittest discover -s experiments/scripts -p 'test_*.py'
python3 -m unittest discover -s demo -p 'test_*.py'
```

For follow-up replications, the `2x2x2` trace matrix, designed overlap grids,
figure regeneration, and the five-minute presentation walkthrough, see
[`experiments/README.md`](experiments/README.md) and
[`experiments/rehearsal.md`](experiments/rehearsal.md).

## Repository Map

| Path | Contents |
| --- | --- |
| [`demo/`](demo/README.md) | Standalone interactive demo ([`demo/index.html`](demo/index.html), hosted at [kv.kplanky.dev](https://kv.kplanky.dev)), deterministic builder (`build.py`), and `36` verification tests. |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Event-clock simulator architecture: finite KV cache, nonpreemptive rounds, equal-sharing link, forecasting policies, and Mooncake audit rules. |
| [`experiments/`](experiments/README.md) | Study map, immutable preregistration protocols, all `11` reports, `10` deterministic SVG figures, audit scripts, and the [release rehearsal guide](experiments/rehearsal.md). |
| [`profiles/`](profiles/README.md) | Verified Vidur Llama 3 8B A100 timing table (`a100.csv`), CPU-only exporter, and [hardware qualification audit](profiles/qualification.md). |
| `src/`, `examples/`, `tests/` | Rust discrete-event simulator, CLI subcommands, overlap audit binaries (`check_overlap`, `check_overlap_source`), and `72` locked tests. |
| `data/mooncake/` | Unmodified Mooncake FAST '25 Conversation and Tool/agent JSONL traces under the [Apache 2.0 license](data/mooncake/LICENSE-APACHE). |
