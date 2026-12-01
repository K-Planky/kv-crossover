# Source-queue crossover, v1 registration (S36)

**Go for the matched, setup-qualified grid. No crossover or policy outcomes
were measured for this registration.** The [destination-overlap forces](overlap-forced-results.md)
found four B-only practical interior wins, all slower than A/12; the
[paired grid](overlap-paired-results.md) tied at fixed scheduler-aware and
contention-aware forecasts. Vary real work ahead of the source blocker to
ask whether a B interior cut becomes the best placement across both workers,
and whether the unchanged router captures that opportunity at acceptable
cost. This is a designed stress follow-up motivated by those known results,
not independent validation, a prevalence estimate, or a production claim.
No fresh trace, CPU benchmark, stale telemetry or release-gate change.

## Sealed inputs and matched controls

The [registration](overlap-source-v1.toml) pins the S35 base revision and
inherits the complete [destination grid/feed](overlap-v1.toml),
[protocol](overlap-v1.md), paper config and A100 CSV by SHA-256. Use the
same physical replay, two workers, 48 GiB KV per worker, 8,192-token context,
512-token/64 MiB blocks, 128-token prefill chunks, eight-request decode cap,
shared 4,096-phase forecast cap and TTFT/TPOT targets of 1,000/100 ms. Keep all
three B prompt lengths and six rates at **each** A level. The baseline is
exactly the original ten rows with IDs 1–10, not an empty precursor or a
renumbered control. Both later baseline runs must match the corresponding
S34/S35 evidence directly (original IDs, ordered events and ledgers).

Elevated levels add just one disjoint cold A-only request (family 6, 8,191
input tokens, one output token) forced ahead of the original disjoint A
blocker. The pinned table gives it isolated service `T = 1,150,734,346 ns`
(64 cold prefill chunks plus singleton decode). Set its arrival at blocker
arrival − T + target added wait, for waits `2T/5` and `4T/5`, rounded to the
nearest ms with ties earlier. The waits bracket the table's 834.696 ms of
cold prefill for the shared prefix, not a particular placement outcome.
Both arrivals precede B's neighbor at 4,900 ms. The precursor is elevated
ID 3; original IDs 1–2 stay fixed and original IDs 3–10 become 4–11.
Retain original input rows, full blocks and tail hashes (use the **original**
ID in `1000 × family + 100 + original_id` for inherited partial tails).
Apply the existing no-copy setup placements. The probe and continuation
request times and lengths do not change. Offer the same five measured rows
in `[5000,7500)` ms and follow them through drain: IDs 6–10 in the original
level, IDs 7–11 in both elevated levels. The neighbor (ID 3 or 4) and all
other setup work remain outside that cohort.

### Setup-only witness

A's reference busy end is the first decode completion of the **original A
blocker** with the probe unplaced and no service from any continuation. It
can be after the first continuation would arrive. It is not an actual
probe dispatch or TTFT. The pinned service of the original blocker is
1,131,200,486 ns. The exact acceptable ticks below are calculated as
`4995 ms + isolated blocker service + max(0, precursor arrival + T − 4995 ms)`
(no precursor term in the original level). Require the rounded actual added
wait within half a millisecond of its target by construction, the three
distinct markers, and identical A views and markers within each source
level across B/rate. Do not adjust the ladder if a control fails.

| A level | Precursor arrival (ms) | Acceptable A busy end (ns) | Added wait (ms) |
| :--- | ---: | ---: | ---: |
| `original` | — | 6,126,200,486 | 0 |
| `two_fifths` | 4,305 | 6,586,934,832 | 460.734346 |
| `four_fifths` | 4,765 | 7,046,934,832 | 920.734346 |

At the probe only the two warm-ups have finished (128 tokens each, hence
observed mean 128). The precursor's predicted decode is bounded to one by
its **public** remaining context, not by reading its recorded output; actual
completion history may differ across levels after the probe, and across
arms once placements diverge. The witness checks legality without scoring:
A retains its twelve shared blocks and can reuse them; B is cold and can
recompute or copy any of the twelve positive lengths; there are no pending
transfers. It maps B's IDs and checks its full worker view, ordered B work
and neighbor token count through the zero-copy B busy end against the
original level. That end is B's older prompt's first decode (batched with
the neighbor); the witness stops before probe prefill. One setup fork per
positive B cut checks the required batch and observed receipt through that
same marker. Each is an independent attempt on the idle physical link. The
old S33 setup figures carry over unchanged:

| B prompt | B busy end relative to the probe (ms) | Covered cuts at ascending rates |
| ---: | ---: | :--- |
| 128 | 23.039226 | 0, 0, 0, 0, 0, 4 |
| 1,536 | 322.929683 | 1, 2, 3, 4, 6, 12 |
| 4,096 | 885.322426 | 5, 7, 8, 12, 12, 12 |

Coverage counts positive B cuts whose own last required block is usable by
the reference marker. `none` = 0, `some` = 1–11, `all` = 12; an empty legal
extension set is a failed control, not `none`. A tie at the marker counts if
published before dispatch; there are no exact ties in this grid. The idle
link tick is `probe + ceil(k × 64 MiB × 10^9 / rate_bytes_per_second)`.
A missing witnessed tick means it is not covered, not a prediction of the
actual receipt under later contention. Keep 5 `none`, 9 `some` and 4 `all`
for each A level (54 cells, 648 positive-cut witnesses).

Without scoring, bound phases per candidate by `2 × remaining_prefill_chunks
+ 1` (at most one decode before each chunk and one after the last, including
any running phase).
A's local suffix is ready immediately. On B include all remaining blocker
chunks and up to the cold proposal's 51 chunks even on copy candidates. B
can also spend at most 128 decode-only turns before the proposal is ready:
both older jobs fit in the same batch and each has at most the observed mean
128 remaining in projection. Sum the A bound and two B bounds for longest,
or the A bound and thirteen B bounds for budgeted. Use actual **processed
prompt** progress at the probe, not recorded remaining decode lengths.
These conservative bounds must be below 4,096 on every common probe view.
The witness maxima are 823 for longest and 4,068 for budgeted; this does not
bound the later decisions.

From the repository root with the pinned Rust toolchain:

```sh
(
  out=target/overlap-source-v1/setup
  mkdir -p "$out" || exit 1
  if [ -d "$out/audit.json" ]; then
    printf '%s\n' "$out/audit.json is a directory" >&2
    exit 1
  fi
  pending=$(mktemp "$out/.audit.XXXXXX") || exit 1
  trap 'rm -f "$pending"' EXIT
  cargo run --release --locked --example check_overlap_source > "$pending" &&
    mv -f "$pending" "$out/audit.json"
)
```

The example verifies the frozen inputs and emits a complete JSON array only
after all controls pass. Each cell gives the source and B markers, B's
ordered setup phases, neighbor token counts, phase bounds and per-cut
coverage witnesses (all ticks in ns). It reads no trace, runs no scoring,
probe service or continuation, and does not execute either outcome stage.
The publish command preserves a previous audit on failure. The laptop budget is 54 reference
replays plus 756 forces in S37, then 108 paired-policy executions in S38,
excluding checks (10 or 11 requests per replay). The existing S34–S35 runs
are short; tripling the small grid fits the replay budget. Verify full
ledgers and publish results in those two separate sessions, not here.
Reserve `target/overlap-source-v1/forced/` and `target/overlap-source-v1/paired/`.
No writes to `target/paper/`, `target/followup-v1/` or `target/overlap-v1/`.

## S37 — Forced placements (not run)

Run the unmodified **longest / scheduler-aware / contention-aware** reference,
then re-create each pre-probe event stream and full arrival view and force
all 14 legal placements (A/12 and B/0–12). Only that placement is overridden;
use the same reference continuation through drain. Force the reference's own
placement as a full event and ledger parity check. Report best B interior
(1–11), both B endpoints and A/12. Compare first-token ticks; equal ticks are
ties. Call a B-only interior win practical only if it saves ≥20 ms against
**each** B endpoint; a practical global interior win also needs ≥20 ms
against A/12. Mark missing comparisons undefined and retain branches with
no token or incomplete generation. A first token can enter TTFT comparisons
even for an incomplete response. Report measured A markers, adjacent-cut
readiness/dispatch/TTFT changes and competing batches and actual receipt
ticks versus idle-link ticks. A subsequent arrival can launch or join a
batch or change queue order; distinguish these effects before attributing
time changes to waiting on A. Report focal TTFT, physical receipts, neighbor
gaps, continuation outcomes and all fallbacks through drain.

## S38 — Paired replay and frozen verdict (not run)

Run every cell regardless of S37's result. Compare **budgeted minus longest**
with unchanged scheduler-aware compute and contention-aware link forecasts;
both route all five measured arrivals and drain independently. Compare the
probe's predicted and forced outcomes on the matching initial view, then
report executed differences separately. Identify which placements the new
choices replace. Use cells as equally weighted units, not independent
deployments. Report all cells; break out each A level × overlap regime,
the exact baseline and the full grid. The **primary benefit slice** is the
18 `some` cells across **both elevated levels**, defined by the setup witness.

Use [S35's frozen decision rule](overlap-v1.md#s35-paired-policy-verdict-regardless-of-s34s-winner)
with that slice. Require at least one strict interior probe selection in the
slice and either path:

- **Latency:** mean paired focal TTFT saving ≥20 ms in the slice, and
  non-increasing full-grid drain bytes.
- **Bytes:** mean paired physical saving ≥64 MiB/cell in the slice, mean
  focal TTFT regression there ≤5 ms, and non-increasing full-grid drain bytes.

**Both paths** require every cell (including baseline and outside the primary
slice) to have two probe first tokens, ≤20 ms probe TTFT regression, no
negative net on-time delta and no newly incomplete ID in the offered cohort.
The corresponding v1-ID-3 neighbor must complete and have at least one
qualifying gap in both arms, with regressions ≤5 ms for nearest-rank p95 and
≤25 ms for max. Count consecutive token gaps with both endpoints at or after
the probe, through drain. Count physical bytes once per block receipt through
drain, not per joined request. Use the existing on-time ledger rule and
2.5 s per measured cell (sum durations for pooled goodput); failures miss,
and a completed one-token response needs only TTFT. Report per-ID on-time
gains/losses and probe vs continuation separately. A lower continuous TTFT
that does not cross a target is not a new on-time arrival. TPOT requires two
or more tokens; report missing metrics and incomplete statuses without
imputing values, and report TTFT wins/ties/losses at tick resolution. Keep all
cells in the denominator; a missing required verdict metric makes the
menu-only verdict unavailable. If either arm falls back on any routed
arrival, keep the result, report ID, arm, phases and symmetric/asymmetric
fallback, and withhold the menu-only verdict. Phase counts are not CPU time.
Report bounds and trade-offs even when neither benefit path passes.

S37/S38 must refuse input drift, publish atomically, reproduce byte-identical
audits, and verify protected roots remain unchanged. Do not tune levels,
replace failed cells or exclude losses. A post-freeze correctness fix
requires a new protocol version and labeled reruns.
