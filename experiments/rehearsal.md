# Release Rehearsal: From a Prefix Cut to a Paired Outcome

This guide walks through reproducing every completed study, regenerating the checked-in SVG figures and offline interactive demo, running all verification suites, and presenting the results in five minutes. Start in a clean Git checkout and follow the [README quick-start prerequisites](../README.md#quick-start-laptop-only-no-gpu). A laptop is sufficient; neither the replays nor the demo require a GPU or a web server.

## Full Rebuild and Verification Checklist

### Step 1: Primary reproduction and reconciliation

Run the primary experiment and wait for `Complete results`, then reconcile all 96 ledgers, the Request 1076 burst, and the `1x` boundary controls:

```sh
cargo run --release --locked -- reproduce --config experiments/paper.toml
python3 experiments/scripts/check_comparison.py
python3 experiments/scripts/check_burst.py
python3 experiments/scripts/check_boundary.py
```

Keep `target/paper/` intact. For an exact before/after isolation check, copy `target/paper/` to a fresh path outside `target/` now and compare that copy with `diff -rq` after running Steps 2 and 3.

### Step 2: Interactive demo rebuild and verified audit cache

You can open the checked-in standalone [`../demo/index.html`](../demo/index.html) (`~492 KiB`, `504,206` bytes) directly in any browser without running a build. To rebuild the full bundle from locked Rust binaries into a fresh directory (isolated in a scratch workspace so `target/paper/` is never touched), atomically populate the complete verified `target/audit-cache` directory used by the shared figure renderer and cache-based demo tests, and verify byte identity against the tracked file:

```sh
python3 demo/build.py target/demo --save-cache target/audit-cache
cmp target/demo/index.html demo/index.html
```

Once `target/audit-cache` exists, `python3 demo/build.py target/demo-cached --from-cache target/audit-cache` rebuilds the identical bundle in `~6 s` after checking both structural reconcilers and deterministic artifact SHA-256 digests. Before presenting or running `cargo clean`, copy any generated outputs you want to keep (such as `target/paper/` figures or `target/demo/`) **outside** `target/`.

### Step 3: Follow-up rebuilds, overlap audits, and figure checks

Use each report's isolated rebuild commands (all write outside `target/paper/`):

1. **Follow-up v1 replays and reports (`target/followup-v1/` and `target/scoring/`):**
   - [Designed A100 policy grid](designed-results.md#rebuild-and-audit) (`run-designed` and `experiments/scripts/designed_atlas.py`)
   - [Held-out reset and continuous replication](replication-results.md#rebuild-audit-and-schema) (`run-followup` and `experiments/scripts/replication.py`)
   - [Continuous 1x trace matrix](trace-matrix-results.md#rebuild-audit-and-schema) (`run-trace-matrix` and `experiments/scripts/trace_matrix.py`)
   - [Placement regret sample](placement-regret-results.md#rebuild-and-read-the-audit) (`run-placement-regret`)
   - [Laptop scoring microbenchmark](scoring-results.md#reproduce-and-inspect) (`bench-scoring`; compare winners, candidate/phase counts, and fallback flags rather than raw wall-clock samples)
2. **Designed overlap and source-queue audits (`target/overlap-v1/` and `target/overlap-source-v1/`):**
   - Setup witnesses: `cargo run --release --locked --example check_overlap` and `cargo run --release --locked --example check_overlap_source`
   - [Destination-overlap forced cuts](overlap-forced-results.md#reproduce-and-inspect) (`--forced`) and [paired policies](overlap-paired-results.md#rebuild-and-inspect) (`--paired`)
   - [Source-queue forced cuts](overlap-source-forced-results.md#reproduce-and-inspect) (`--source-forced`) and [paired policies](overlap-source-paired-results.md#reproduce-and-inspect) (`--source-paired`)
3. **Verify all 10 checked-in SVG figures (`experiments/figures/*.svg`):**
   - Compare the three reporter-generated SVGs (`atlas.svg`, `paired-deltas.svg`, `pooled-contrasts.svg`) with `experiments/figures/designed-atlas.svg`, `experiments/figures/replication-deltas.svg`, and `experiments/figures/trace-matrix-contrasts.svg` using `cmp`.
   - Using the complete verified `target/audit-cache` saved in Step 2, render the remaining seven figures to a fresh directory and compare every SVG byte-for-byte:

```sh
tmp_figs=$(mktemp -d target/rehearsal-figs.XXXXXX)
python3 experiments/scripts/render_figures.py "$tmp_figs" --audit-cache target/audit-cache
for f in "$tmp_figs"/*.svg; do
  cmp "$f" "experiments/figures/$(basename "$f")"
done
```

### Step 4: Verification test suites

Run all Rust and Python checks from the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
python3 -m unittest discover -s experiments/scripts -p 'test_*.py'
python3 -m unittest discover -s demo -p 'test_*.py'
```

Expected verified test counts:
- **Rust (`72` tests):** `32` library unit tests, `5` binary unit tests, `23` integration tests (`clock`, `designed`, `inspect`, `placement_regret`, `prefix`), and `12` overlap example tests (`10` in `check_overlap`, `2` in `check_overlap_source`).
- **Python scripts (`13` tests):** figure determinism/accessibility/em-dash checks (`test_figures.py`), replication ledger pairing (`test_replication.py`), and trace-matrix reconciliation (`test_trace_matrix.py`).
- **Python demo (`36` tests):** end-to-end cache determinism, `--save-cache` round-trip, two-layer tamper rejection across all primary/follow-up/overlap inputs (including raw-byte LF-to-CR checks), standalone offline fallback, CSV/SVG export validity, data reconciliation across all six views, destination collision safety, zero step-code guard, and em-dash guard (`demo/test_demo.py`).

---

## Verified Rehearsal Timings and Footprints

These are elapsed laptop wall times, **not** simulated event-clock service times or performance guarantees.

### Original primary and follow-up clean-clone rehearsal

Rehearsed at commit `dd1d59347b6037439ef40571cb5e22ae194e2952` on an Intel Core i5-12500H laptop (Ubuntu 24.04 under WSL2, pinned Rust `1.99.0`, Python `3.12`):

| Run | Elapsed wall time | Output footprint |
| --- | ---: | ---: |
| Primary reproduction (`reproduce`) | `11.1 s` first build (cached crates); `1.0 s` built | `3.6 MiB` |
| Designed policy grid and atlas | `0.3 s` built | |
| Held-out replication and report | `4.8 s` built | |
| Continuous trace matrix and report | `13.9 s` built | |
| Placement regret sample | `0.2 s` built | `~94 MiB` across the four follow-up replays and reports |
| Laptop scoring microbenchmark | `4.2 s` built | `25 MiB` |

Allow about `220 MiB` for the release build and the outputs above on that host; format/lint/test builds, overlap audits (`~65 MiB` combined across setup, forced, and paired JSONs), and saved copies use extra space. Fresh online toolchain and crate downloads were not timed.

In that clean-clone check, follow-up runs left all `152` primary files byte-identical, and a damaged second trace failed integrity checks without replacing the prior complete `target/paper/` directory; after restoring the input, primary, matrix, and numbered backups reproduced identically.

### Updated standalone interactive demo rebuild

Measured separately on the current layout (`demo/README.md`, warm release binaries built):
- Full live rebuild (`python3 demo/build.py target/demo --save-cache target/audit-cache`): `~31 s` wall time (runs `reproduce` inside an isolated temporary workspace so `target/paper/` is untouched).
- Cached rebuild (`python3 demo/build.py target/demo-cached --from-cache target/audit-cache`): `~6 s` wall time.
- Standalone [`../demo/index.html`](../demo/index.html): `~492 KiB` (`504,206` bytes), byte-identical across live and cached builds, with offline keyboard flow and embedded static SVG fallback checked at `1280x720` and `320x640`.

---

## Five-Minute Walkthrough

Open [`../demo/index.html`](../demo/index.html) offline (see [`../demo/README.md#at-the-projector-1280x720-walkthrough`](../demo/README.md#at-the-projector-1280x720-walkthrough) for tab keyboard navigation):

1. **Can a partial copy win? (Tabs 1 and 2)** Start with the `12`-block Mooncake pair (`6,144 tokens / 768 MiB`) and the synthetic `768 MiB` crossover map: at `12.5 GiB/s` and `100 ms` Worker A backlog, one independent equal copy slows transfer from `70` to `130 ms`, flipping the winner to `100 ms` cold recompute. Then switch to the synthetic four-block hand fixture, keep results hidden, and ask the audience to pick a cut from `B/0` to `B/4`. Reveal the measured times (`90, 80, 70, 80, 90 ms`): two blocks arrive inside Worker B's `40 ms` busy phase, while a third adds `20 ms` of exposed copy wait to save only `10 ms` of prefill.
2. **Prediction is not execution. (Tab 3)** Switch to Tool/agent Request 1076, a post-selected simulated counterfactual. Show the `-50` to `+100 ms` decision zoom (or the saved callout below), then point to actual first tokens on the seconds-scale timeline. The serial forecast picked `A/14` at `20.774 s` predicted TTFT; actual executed TTFT was `4.466 s`, while the same-history forced `B/14` branch took `1.662 s` under nominal continuation. All four legal branches miss the `1,000 ms` TTFT target and leave the measured cohort unchanged at `133/325` on time.
3. **Did contention tracking or extra cuts pay on traces, and when does partial copying cross over? (Tabs 4 and 5)** In the original `1x` windows, independent link overlap occurred on `0/274` Conversation and `1/845` Tool/agent arrivals; in the continuous held-out replication, `98/2,920` and `87/8,238` overlapped, yet `0` changed predicted TTFT and `0` flipped winners. In the continuous `2x2x2` trace matrix, scheduler-aware compute drove the largest pooled gains (`+0.049 / +0.046 req/s` at fixed longest menu), widening the menu netted just `+1` and `+8` on-time arrivals (saving `2.375` and `6.188 GiB`), and no contrast cleared `+0.1 on-time requests/s`. Remember the A100 `<= 8,192`-token caveat: Conversation retains only `14.95%` of its unlimited-history reusable prefix tokens. Finish on Tab 5 (the 54-cell A100 source-queue grid): pushing A's queue wait higher (`+460.7 ms`, `+920.7 ms`) produces `7/18` elevated-`some` cells where budgeted partial cuts beat all three endpoints (`95.5-317.7 ms` faster) and cut drain traffic (`-78.2 MiB/cell`), yet all `7` still miss `1,000 ms` TTFT so goodput stays tied (`243/270`, `1.800 req/s`).

### Saved callout: first 100 ms of the `A/14` reference branch

Time zero is the common arrival tick of Requests `1061` and `1076`. These marks appear in Tab 3's `-50` to `+100 ms` decision zoom and are **not** first-token times:

| Mark | Offset from 1076's arrival | Evidence |
| --- | ---: | --- |
| A ready for 1076 at nominal bandwidth | `+10 ms` | Forecast |
| A ready for 1076 with link sharing | `+20 ms` | Forecast |
| **A** receives two blocks for **1076** | **`+20 ms`** | Batch receipt in replay |
| **B** receives two blocks for **1061** | **`+20 ms`** | Independent batch receipt in replay |

The forecast marks come from `burst-nominal-scores.csv`; the observed marks come from `burst-nominal-events.csv` and the matched receipt log in `inspect-1076.json`. Both readiness estimates yield the same predicted TTFT (`20.774 s`) because Worker A's `20.749 s` serial compute backlog exceeds both.

**Offline fallback and Q&A:** If JavaScript is disabled or unavailable, [`../demo/index.html`](../demo/index.html) automatically renders an embedded static fallback (`hand.svg`, `trace.svg`, and reconciled summary tables). Running `python3 demo/build.py target/demo` also exports standalone `hand.svg`, `trace.svg`, `branches.csv`, and `timeline.csv` alongside your saved `target/paper/burst-nominal.svg`. Never present output from a failed rerun. For an optional live Q&A inspection of another qualified arrival in the same `1x` Tool/agent window, see [`../demo/README.md#live-qa-inspect-another-qualified-request`](../demo/README.md#live-qa-inspect-another-qualified-request).

---

## Not Measured and Scope Limits

Destination-overlap (`18` cells) and source-queue crossover (`54` cells) boundaries were mapped on designed A100 grids (see [`overlap-forced-results.md`](overlap-forced-results.md) through [`overlap-source-paired-results.md`](overlap-source-paired-results.md)). The following remain unmeasured and outside the claims of this study:

- **Link-only `100 ms` telemetry aging:** The primary delayed-report control ages queue, cache, output-mean, and link observations together and does not isolate stale link telemetry alone.
- **Omitted long-context prompts:** Requests exceeding `8,192` total tokens (`85.05%` of Conversation unlimited-history reusable prefix tokens) are excluded by the Llama 3 8B A100 context cap and were not replayed.
- **Production deployment and untouched traces:** Real GPU serving stacks, non-uniform interconnects, wall-clock router latency inside simulated timing, and validation on untouched traces are outside scope.
