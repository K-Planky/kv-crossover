# Decision microscope: demo and audit

From a Git checkout with the [project prerequisites](../README.md#reproduce-the-crossover-and-trace-comparisons) and Python 3.11+, run from the root:

```sh
python3 experiments/microscope.py target/microscope
```

Open `target/microscope/index.html` directly (`file://`). The HTML embeds all
nine replay branches, graphics, and controls. You can copy just that file to
another computer; keep the other files alongside it for the fallback links.
No server, network access, or GPU is needed to open it. The first rebuild may
need the pinned Rust toolchain and crates; the builder runs three locked release
commands, not the primary experiment or the v1 matrices. Choose a fresh output
directory for each run. An input or replay failure leaves existing bundles
untouched. The three input exports are saved alongside the exhibit so it can be
audited without rerunning anything.

## At the projector (1280×720)

1. Start with **Hand fixture**. Show the two prompt-prefix diagrams, B’s 40 ms
   remaining phase and the 20 ms per block link. Ask the audience to pick from
   the five measured cuts on B. Tab to the choices, use arrow keys, then Tab to
   **Commit guess and reveal** and press Enter. Two blocks cover the wait; a
   third adds 20 ms of wait to save 10 ms of prefill. Compare the two endpoints:
   each takes 90 ms, for different reasons. These are constructed costs, not
   timings from the A100 table.
2. Change **Evidence** to **Tool/agent 1076**. Show the 12 vs. 14 resident blocks
   and 1061’s independent B-bound traffic. Pick and commit a branch, then use
   **Compare a measured branch** to switch to `A/14` (the nominal reference)
   and `B/14` (wait). At `A/14`, forecast readiness for 1076 is +10 ms nominal
   and +20 ms aware. The actual A receipt for 1076 and B receipt for 1061 are
   both at +20 ms. The 0–100 ms and seconds-scale views share zero at arrival;
   the forecast-ready marks are not receipts. 935’s two next tokens are shown
   with its prior token and the gaps they span. Waiting on B is faster for
   1076 in this replay, but all four placements miss the first-token target.
3. Keep the evidence labels visible. The [1076 decision card](inspect-1076.md)
   is one post-selected **simulated intervention**: force one decision, then
   continue nominal routing. Later placements can change. The [designed
   grid](designed-results.md), [continuous trace cohorts](trace-matrix-results.md)
   and [six registered reset cases](placement-regret-results.md) have separate
   denominators and scope. The hand fixture is not part of any of those counts.

**Static fallback:** Save `hand.svg` and `trace.svg` before the demo. Show the
hand costs and ask for a guess before opening `hand.svg`, then use `trace.svg`
for the four trace alternatives. Both distinguish observed and predicted TTFT
and include exact display values and new MiB. Save the [100 ms callout](rehearsal.md#saved-callout-first-100-ms-of-the-a14-reference-branch)
for the readiness/receipt comparison if scripting or the projector fails.

## Ask for another ID

Use an audience-chosen qualified source line inside the same measured window.
For example, 1061 is in that window. With the release binary already built at
the default Cargo location:

```sh
time target/release/kv-crossover inspect --config experiments/paper.toml \
  --trace toolagent --window-start-ms 120000 --load 1 --policy nominal \
  --request-id 1061 > target/qa-1061.json
```

Only use the JSON after a successful exit. Unknown, filtered, or out-of-window
IDs and illegal forced cuts fail explicitly; do not substitute an unmeasured
branch. This Q&A command does not republish the fixed exhibit. In rehearsal on
an i5-12500H, an already-built release run for 1061 took about 0.07 s and
produced four measured branches. That excludes compilation and is not a latency
guarantee for a different ID or laptop.

## Read the rows

- `branches.csv`: one row per displayed worker and **total** reusable prefix
  cut; the cut includes resident blocks. Predictions and observed times are
  distinct columns, in ns. New bytes are physical payload (1 MiB = 1,048,576
  bytes); joined bytes are already-in-flight dependencies, not new payload.
  Whole-run trace bytes include warm-up and drain. The matched cohort and
  on-time counts refer only to measured arrivals, even if they emit later.
- `timeline.csv`: event and forecast-readiness rows keyed by fixture, focal
  ID, worker and cut. `request_id` is the subject of that mark (e.g. 935 for a
  neighbor token); `arrival_ns` is always the focal arrival. `offset_ns` is
  relative to it, negative for the last pre-decision token. Receipt rows show
  only the decision-time trace batches in the 0–100 ms crop. Not all plotted
  event kinds have a worker or block count. Full trace branch evidence,
  including neighbors not shown and receipts outside the crop, is in
  `inspect-1076.json`.
- The source revision and configuration accompany rows. The hand configuration
  is compiled into `src/replay/prefix_oracle.rs` and `src/profile.rs`, so has no
  external config digest. A rebuild with edited replay inputs or source labels
  that difference rather than presenting it as the clean revision's replay.
