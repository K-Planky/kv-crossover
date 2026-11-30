# Release rehearsal: from a prefix cut to a paired outcome

This is a guide to the completed primary and v1 experiments, not a new run
protocol. Start in a clean Git checkout and follow the
[README prerequisites](../README.md#reproduce-the-crossover-and-trace-comparisons).
A laptop is sufficient; neither the replay nor the demo needs a GPU or a server.

## Prepare and verify

1. Run the [primary reproduction and all three checkers](../README.md#reproduce-the-crossover-and-trace-comparisons).
   Wait for `Complete results`. Keep this `target/paper/` intact. For an exact
   before/after check, copy it to a fresh path outside `target/` and compare
   that copy with `diff -rq` after the extension runs.
2. Use the published rebuild commands for the [designed grid](designed-results.md#rebuild-and-audit),
   [reset and continuous replication](replication-results.md#rebuild-and-audit),
   [continuous trace matrix](trace-matrix-results.md#rebuild-and-audit),
   [placement regret](placement-regret-results.md#rebuild-and-read-the-audit),
   and [scoring benchmark](scoring-results.md#reproduce). Use fresh paths as
   directed. Compare the regenerated atlas, paired-delta and pooled-contrast
   SVGs with their checked-in counterparts. For scoring, compare winners and
   work counts, not wall-clock samples.
3. Run `python3 experiments/microscope.py target/microscope`. Open
   `target/microscope/index.html` locally. Before presenting, save the bundle
   and `target/paper/` figures outside `target/`. Save or print the callout
   below too. `cargo clean` removes generated results at the default paths.

### What was verified

The replay source and inputs at `dd1d59347b6037439ef40571cb5e22ae194e2952`
were rehearsed in a clean local clone on an Intel i5-12500H laptop (Ubuntu
24.04 under WSL2, pinned Rust 1.99.0, Python 3.12). These are elapsed wall times
for that run, not simulated service times or performance guarantees:

| Run | Time | Output footprint |
| --- | ---: | ---: |
| Primary | 11.1 s first build with cached crates; 1.0 s built | 3.6 MiB |
| Designed grid and atlas | 0.3 s built | |
| Replication and report | 4.8 s built | |
| Trace matrix and report | 13.9 s built | |
| Placement regret | 0.2 s built | ≈94 MiB for the four v1 replays and reports together |
| Scoring benchmark | 4.2 s built | 25 MiB |
| Microscope bundle | 0.3 s built | 0.53 MiB |

Allow about 220 MiB for the above release build and its outputs on this host;
format/lint/test builds and saved copies use extra space. Fresh online toolchain
and crate downloads were not timed. `cargo fmt --all -- --check`,
`cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`
(60 tests), and the 12 Python reporter tests passed. The latter can be run with
`PYTHONPATH=experiments python3 -m unittest experiments.test_microscope experiments.test_replication experiments.test_trace_matrix`.

The extension left all 152 primary files byte-identical. The three checked-in
v1 figures regenerated exactly. In the disposable checkout a damaged second
trace failed integrity checks without replacing the previous complete primary
run or publishing a new exhibit. After restoring the input, primary, matrix
and exhibit reproduced; the numbered primary backup also matched. Keyboard
flow and saved SVG fallback were checked offline at 1280×720 in Chromium;
a physical projector and live audience were not tested.

## Five-minute walkthrough

1. **Can a partial copy win?** Hide the results, display the synthetic hand
   setup, and ask for a cut from 0 to 4. Reveal the measured times: 90, 80,
   **70**, 80, 90 ms. The first two blocks arrive by the end of B's 40 ms busy
   phase. The third takes 20 ms of exposed copy time and saves only 10 ms of
   prefill. The endpoints tie: no copy waits 40 ms then computes for 50 ms;
   all four wait for 80 ms of copy then need 10 ms. The [768 MiB hand
   crossover](../README.md#reproduce-the-crossover-and-trace-comparisons)
   is a different synthetic fixture: at 12.5 GiB/s and 100 ms backlog on A,
   an independent equal copy moves transfer from 70 to 130 ms, so 100 ms
   cold recompute wins instead.
2. **Prediction is not execution.** Switch to tool/agent 1076, a
   post-selected simulated intervention. Show the short zoom or the callout
   below, then point to 1076's actual first token on the seconds-scale
   timeline. The serial forecast chose `A/14` and predicted 20.774 s TTFT;
   that executed placement took 4.466 s. The same-history `B/14` forced
   branch took 1.662 s under nominal continuation. Both miss the 1 s target.
3. **Did tracking contention or offering more cuts pay?** In the original
   1× windows, independent overlap was possible for **0/274** measured
   conversation arrivals and **1/845** tool/agent arrivals. In the later
   continuous original-policy replication it was **98/2,920** and
   **87/8,238**, respectively: no winner flipped on those nominal views, and
   separately executed policies tied. In the continuous v1 matrix, scheduler
   forecasts made the largest pooled goodput differences. At fixed scheduler
   and aware link, a wider cut menu netted just **1** and **8** additional
   on-time arrivals, respectively. No pooled contrast cleared **+0.1 on-time
   requests/s**. The A100 context filter retained only 14.95% of conversation's
   potentially reusable prefix tokens
   under the unlimited-history audit. The result cannot establish how often
   omitted long prompts would contend or what a different fabric would do.

### Saved callout: first 100 ms of the `A/14` reference branch

Time zero is the common arrival tick of 1061 and 1076. These are the marks to
point at in the microscope's short view, not first-token times:

| Mark | Offset from 1076's arrival | Evidence |
| --- | ---: | --- |
| A ready for 1076 at nominal bandwidth | +10 ms | Forecast |
| A ready for 1076 with sharing | +20 ms | Forecast |
| **A** receives two blocks for **1076** | **+20 ms** | Batch receipt in replay |
| **B** receives two blocks for **1061** | **+20 ms** | Independent batch receipt in replay |

The forecast marks come from `burst-nominal-scores.csv`; the observed
marks come from `burst-nominal-events.csv` and the matched branch receipt
log in `inspect-1076.json`. The two ready estimates yield the same predicted
first-token time because the predicted compute backlog exceeds both. If the
live run or scripting fails, use the prebuilt `hand.svg` **after** the guess,
then `trace.svg`, this callout, and the saved `burst-nominal.svg`. Do not use
output from a failed rerun. The [microscope guide](microscope.md#ask-for-another-id)
has the optional Q&A command for another qualified arrival.

Not measured: aging only independent-link observations by 100 ms. The
primary joint-delay control does not isolate that effect. Destination-overlap
boundary mapping beyond the hand example and validation on untouched traces
are also future work, not v1 results.
