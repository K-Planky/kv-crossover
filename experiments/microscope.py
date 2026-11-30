#!/usr/bin/env python3
"""Build the offline decision microscope from the two checked replay fixtures."""

import argparse
import csv
from dataclasses import asdict, dataclass
import hashlib
from html import escape
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CONFIG = "experiments/paper.toml"
CONFIG_SHA256 = "3a1544d0e3c3b8e96e63fa2687e6849a7a1bf226448d7038722f7974308c3352"
MIB, MS = 1 << 20, 1_000_000
BLOCK_BYTES = 64 * MIB
ZOOM_NS = 100 * MS
INSPECT_ARGS = (
    "inspect", "--config", CONFIG, "--trace", "toolagent", "--window-start-ms",
    "120000", "--load", "1", "--policy", "nominal", "--request-id", "1076",
)


@dataclass(frozen=True)
class Event:
    kind: str
    offset_ns: int
    request_id: int
    worker: str = ""
    blocks: int | None = None


@dataclass(frozen=True)
class Branch:
    case: str
    config: str
    config_sha256: str
    request_id: int
    arrival_ns: int
    worker: str
    cut: int
    label: str
    suffix_tokens: int
    backlog_ns: int
    nominal_ready_ns: int
    aware_ready_ns: int
    nominal_ttft_ns: int
    aware_ttft_ns: int
    actual_ttft_ns: int
    new_bytes: int
    joined_bytes: int
    events: tuple[Event, ...]
    reference: bool = False
    status: str = ""
    tpot_ns: float | None = None
    on_time: bool | None = None
    cohort_on_time: int | None = None
    cohort_offered: int | None = None
    gained_ids: tuple[int, ...] = ()
    lost_ids: tuple[int, ...] = ()
    run_bytes: int | None = None

    @property
    def key(self):
        return f"{self.case}-{self.worker}-{self.cut}"


def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def hand_branches(raw, scores):
    measured = list(csv.DictReader(io.StringIO(raw)))
    cuts = [int(r["prefix_blocks"]) for r in measured]
    forecasts = [r for r in csv.DictReader(io.StringIO(scores))
                 if r["worker"] == "B" and r["menu"] == "budgeted"]
    by_score = {(r["link_forecast"], int(r["total_prefix_blocks"])): r for r in forecasts}
    require(cuts == list(range(5)) and len(forecasts) == 10
            and set(by_score) == {(f, k) for f in ("nominal", "aware") for k in cuts},
            "hand fixture needs one measured row and both forecasts for each B cut 0–4")
    branches = []
    for k, row in zip(cuts, measured):
        actual, delivered, neighbor = (int(row[f]) for f in
                                       ("ttft_ns", "delivered_bytes", "neighbor_2_offset_ns"))
        nominal, aware = (by_score[f, k] for f in ("nominal", "aware"))
        require(actual == (max(40, 20 * k) + 10 * (4 - k) + 10) * MS
                and neighbor == 40 * MS and delivered == k * BLOCK_BYTES,
                f"hand B/{k}: forced work disagrees with the hand check")
        require(nominal["predicted_backlog_ns"] == aware["predicted_backlog_ns"],
                f"hand B/{k}: forecasts are not from the same queue estimate")
        for score in (nominal, aware):
            require(int(score["new_copy_bytes"]) == delivered
                    and int(score["joined_remaining_bytes"]) == 0
                    and int(score["predicted_blocks_ready_ns"]) == 20 * k * MS,
                    f"hand B/{k}: score and physical work disagree")
        branches.append(Branch(
            "hand", "compiled prefix-oracle fixture", "", 3, 2 * MS, "B", k,
            f"B/{k} · {'recompute' if k == 0 else f'copy {k}'}", 2176 - k * 512,
            int(nominal["predicted_backlog_ns"]), int(nominal["predicted_blocks_ready_ns"]),
            int(aware["predicted_blocks_ready_ns"]), int(nominal["predicted_ttft_ns"]),
            int(aware["predicted_ttft_ns"]), actual, delivered, 0,
            (Event("neighbor_token", neighbor, 2, "B"), Event("first_token", actual, 3, "B")),
        ))
    return branches


def trace_branches(raw):
    run = json.loads(raw)
    require(run["schema"] == "kv-crossover/inspect-v1" and run["trace"] == "toolagent"
            and run["policy"] == "nominal" and run["load"] == 1 and run["request_id"] == 1076
            and run["config_sha256"] == CONFIG_SHA256 and run["source_measurement_ms"] == [120000, 180000]
            and run["targets_ns"] == {"ttft": 1000 * MS, "tpot": 100 * MS},
            "trace fixture needs the checked 1× nominal tool/agent 1076 reset window")
    arrival = run["replay_arrival_ns"]
    require(run["source_arrival_ms"] == 179999 and arrival == 89999 * MS
            and run["block_tokens"] == 512 and run["bytes_per_block"] == BLOCK_BYTES
            and run["input_tokens"] == 7173 and run["local_prefix_tokens"] == {"A": 6144, "B": 7168}
            and run["active_batches"] == [{"destination": "B", "blocks": 2, "remaining_bytes": 128 * MIB}],
            "trace fixture: expected the 1076 prefix and the two independent blocks started by 1061 on B")
    candidates, measured = run["candidates"], run["branches"]
    require(run["forced_reference_matches"] is True and len(candidates) == 4
            and sorted(b["candidate_index"] for b in measured) == list(range(4)),
            "trace fixture needs every measured candidate and a matching forced reference")
    ref = run["reference_candidate_index"]
    require(type(ref) is int and 0 <= ref < 4, "trace fixture: missing reference candidate")
    offered = run["measured_offered"]
    require(offered == 325, "trace fixture: expected 325 qualified arrivals in the measured cohort")
    branches = []
    for b in measured:
        idx = b["candidate_index"]
        candidate = candidates[idx]
        n, a = candidate["nominal"], candidate["aware"]
        p, q = n["placement"], a["placement"]
        worker, k = p["worker"], n["total_prefix_blocks"]
        label = f"trace {worker}/{k}"
        require(n["action"] == a["action"] and k == a["total_prefix_blocks"]
                and worker == q["worker"] and p["predicted_backlog_ns"] == q["predicted_backlog_ns"]
                and n["joined_remaining_bytes"] == a["joined_remaining_bytes"] == 0
                and n["new_copy_bytes"] == a["new_copy_bytes"], f"{label}: mismatched forecasts")
        out = b["outcome"]
        require(out["arrival_ns"] == arrival and out["placement"] == [worker, n["action"]]
                and out["first_ns"] is not None and out["last_ns"] is not None,
                f"{label}: missing token or placement disagrees with the measured branch")
        first, last = out["first_ns"] - arrival, out["last_ns"] - arrival
        require(first == b["observed_ttft_ns"] and 0 < first <= last and out["emitted"] >= 2,
                f"{label}: inconsistent focal token ticks")
        neighbor = [t - arrival for t in b["neighbor_token_times_ns"]["935"]]
        require(len(neighbor) >= 3 and neighbor[0] < 0 <= neighbor[1] < neighbor[2] <= ZOOM_NS
                and all(t < u for t, u in zip(neighbor, neighbor[1:])),
                f"{label}: missing or invalid neighbor token series at decision")
        near = [r for r in b["receipts_after_arrival"] if 0 <= r["time_ns"] - arrival <= ZOOM_NS]
        new = n["new_copy_bytes"]
        require(sum(r["blocks"] for r in near if r["worker"] == "B") == 2
                and sum(r["blocks"] for r in near if r["worker"] == "A") * BLOCK_BYTES == new
                and len(near) == 1 + (new > 0) and (not new or worker == "A"),
                f"{label}: zoom receipts do not reconcile to the two decision-time batches")
        kind = n["action"]["kind"]
        action = {"wait": "wait locally", "recompute": "recompute suffix",
                  "transfer": f"copy {new // BLOCK_BYTES}"}[kind]
        gain, loss = tuple(b["gained_on_time_ids"]), tuple(b["lost_on_time_ids"])
        require(0 <= b["on_time_count"] <= offered
                and b["on_time_count"] == run["reference_on_time_count"] + len(gain) - len(loss),
                f"{label}: measured on-time totals disagree with gained and lost IDs")
        if idx == ref:
            require(all(b[f] == value for f, value in run["reference"].items()) and not (gain or loss),
                    f"{label}: reference and forced reference differ")
        events = [Event("first_token", first, 1076, worker), Event("last_token", last, 1076, worker)]
        events += [Event("neighbor_token", t, 935) for t in neighbor]
        events += [Event("receipt", r["time_ns"] - arrival, 1061 if r["worker"] == "B" else 1076,
                         r["worker"], r["blocks"]) for r in near]
        if new:
            require(all(0 < score["predicted_blocks_ready_ns"] <= ZOOM_NS for score in (n, a)),
                    f"{label}: forecast readiness is outside the decision zoom")
            events += [Event(f"{f}_ready", score["predicted_blocks_ready_ns"], 1076, worker)
                       for f, score in [("nominal", n), ("aware", a)]]
        branches.append(Branch(
            "trace", CONFIG, CONFIG_SHA256, 1076, arrival, worker, k, f"{worker}/{k} · {action}",
            run["input_tokens"] - k * 512, p["predicted_backlog_ns"], n["predicted_blocks_ready_ns"],
            a["predicted_blocks_ready_ns"], p["predicted_ttft_ns"], q["predicted_ttft_ns"], first,
            new, n["joined_remaining_bytes"], tuple(events), idx == ref, out["status"],
            (last - first) / (out["emitted"] - 1), b["on_time"], b["on_time_count"], offered,
            gain, loss, b["run_delivered_bytes"],
        ))
    require([(b.worker, b.cut) for b in branches] == [("A", 12), ("A", 13), ("A", 14), ("B", 14)],
            "trace fixture: expected distinct measured cuts A/12, A/13, A/14 and B/14")
    return branches


def ms(ns):
    return f"{ns / MS:,.3f}"


def svg(title, desc, height, body):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 {height}" role="img"'
            f' aria-label="{escape(title)}" font-family="system-ui,sans-serif" font-size="15" fill="#192b3e">'
            f'<title>{escape(title)}</title><desc>{escape(desc)}</desc>'
            f'<rect width="1000" height="{height}" fill="#f2f6fa" rx="9"/>{body}</svg>')


def axis(left, right, y, maximum, steps, unit):
    return (f'<path d="M{left} {y}H{right}" stroke="#68798b"/>' + "".join(
        f'<path d="M{x:g} {y}v5" stroke="#68798b"/>'
        f'<text x="{x:g}" y="{y + 21}" text-anchor="middle">{maximum * i / steps / unit:g}</text>'
        for i in range(steps + 1) for x in [left + (right - left) * i / steps]
    ))


def timeline(title, unit, maximum, steps, lanes):
    """Event labels passed here are plain text, never markup."""
    left, right = 247, 970
    plot = [f'<text x="16" y="23" font-weight="bold">{escape(title)}</text>']
    desc = []
    for i, (label, color, events) in enumerate(lanes):
        y = 48 + i * 25
        plot += [f'<text x="16" y="{y+5}">{escape(label)}</text>',
                 f'<path d="M{left} {y}H{right}" stroke="#ced9e3"/>']
        for offset in events:
            x = left + offset * (right - left) / maximum
            plot.append(f'<path d="M{x:.3f} {y-7}v14" stroke="{color}" stroke-width="3"/>')
        desc.append(f"{label}: " + (", ".join(ms(t) + " ms" for t in events) or "none"))
    y = 45 + len(lanes) * 25
    plot.append(axis(left, right, y, maximum, steps, unit))
    return svg(title, "; ".join(desc), y + 29, "".join(plot))


def plots(b):
    def times(kind, worker=None):
        return [e.offset_ns for e in b.events if e.kind == kind and (worker is None or e.worker == worker)]

    blue, green, brown = "#1b529b", "#09704f", "#923b12"
    neighbor = [t for t in times("neighbor_token") if t >= 0]
    if b.case == "hand":
        return timeline("Hand fixture · ms after arrival", MS, ZOOM_NS, 5, [
            ("B's running phase ends (ID 2)", brown, neighbor),
            ("First token (ID 3)", green, times("first_token")),
        ])
    s = 1000 * MS
    end = max(5, (max(neighbor + times("last_token")) + s - 1) // s)
    return timeline("Trace zoom · 0–100 ms after 1076", MS, ZOOM_NS, 5, [
        ("1076 nominal ready (forecast)", blue, times("nominal_ready")),
        ("1076 aware ready (forecast)", blue, times("aware_ready")),
        ("A receives for 1076", green, times("receipt", "A")),
        ("B receives for 1061", green, times("receipt", "B")),
        ("935 emits", brown, [t for t in neighbor if t <= ZOOM_NS]),
    ]) + timeline("Same branch · seconds after 1076", s, end * s, end, [
        ("First and last token (1076)", green, times("first_token") + times("last_token")),
        ("Tokens (935)", brown, neighbor),
    ])


def radios(branches):
    return "\n".join(f'<label><input type="radio" name="{b.case}-guess" value="{b.key}" required> '
                     f'{escape(b.label)}</label>' for b in branches)


def result(b):
    is_trace = b.case == "trace"
    n_times = [e.offset_ns for e in b.events if e.kind == "neighbor_token"]
    neighbor = (f'ID 935: prior {ms(n_times[0])} ms; next +{ms(n_times[1])}, +{ms(n_times[2])} ms. '
                f'Gaps {ms(n_times[1] - n_times[0])} and {ms(n_times[2] - n_times[1])} ms.' if is_trace
                else f'ID 2: only token at +{ms(n_times[0])} ms (B’s running phase ends).')
    copy_notice = (f' {b.run_bytes / MIB:,.0f} MiB delivered in the whole drained run.' if is_trace else '')
    detail = ''
    if is_trace:
        receipts = '; '.join(f'{e.worker} ← {e.blocks} block(s) for {e.request_id} at +{ms(e.offset_ns)} ms'
                             for e in b.events if e.kind == 'receipt')
        last = next(e.offset_ns for e in b.events if e.kind == "last_token")
        detail = (f'<p><b>Observed receipts:</b> {receipts}. In the seconds view, the first 0.1 s is the zoom above; '
                  f'1076’s last token is at +{ms(last)} ms.</p>'
                  f'<p><b>Trace outcome:</b> {escape(b.status)}, mean TPOT {ms(b.tpot_ns)} ms, '
                  f'{"on time" if b.on_time else "not on time"}. '
                  f'<a href="#evidence">Measured cohort</a>: {b.cohort_on_time}/{b.cohort_offered} on time; '
                  f'{len(b.gained_ids)} gained / {len(b.lost_ids)} lost vs nominal continuation.'
                  f'{" This is the forced nominal reference." if b.reference else ""}</p>')
    return f'''<section class="branch" id="{b.key}" hidden>
  <h3>{escape(b.label)}</h3>
  <div class="cards">
    <div><b>Serial forecasts</b><strong>{ms(b.nominal_ttft_ns)} / {ms(b.aware_ttft_ns)} ms</strong>
      <span>TTFT, nominal / aware</span></div>
    <div><b>Forced replay</b><strong>{ms(b.actual_ttft_ns)} ms</strong><span>observed TTFT</span></div>
    <div><b>Physical copy</b><strong>{b.new_bytes / MIB:g} MiB new</strong>
      <span>{b.joined_bytes / MIB:g} MiB joined (not new).{copy_notice}</span></div>
    <div><b>Already decoding</b><span>{neighbor}</span></div>
  </div>
  <p><b>Predicted breakdown:</b> max(queue {ms(b.backlog_ns)} ms, blocks ready
    {ms(b.nominal_ready_ns)} / {ms(b.aware_ready_ns)} ms) + prefill of {b.suffix_tokens:,} tokens + first decode.</p>
  <div class="plots">{plots(b)}</div>
  {detail}
</section>'''


def fallback(branches):
    trace = branches[0].case == "trace"
    title = "Trace replay · forced counterfactuals for 1076" if trace else "Hand fixture · forced cuts on B (synthetic)"
    observed = [b.actual_ttft_ns for b in branches]
    step = 5000 * MS if trace else 20 * MS
    require(all(b.nominal_ttft_ns == b.aware_ttft_ns for b in branches),
            "fixture changed: the static comparison expects matching nominal/aware TTFT forecasts")
    maximum = max(max(b.nominal_ttft_ns, b.actual_ttft_ns) for b in branches)
    steps = (maximum + step - 1) // step
    limit = steps * step
    left, right = 222, 690
    body = [f'<text x="18" y="30" font-size="22" font-weight="bold">{title}</text>',
            '<text x="18" y="57">Bar = observed first token; diamond = serial forecast (both link estimates agree here).</text>',
            '<text x="712" y="93" font-weight="bold">Observed / predicted (ms) · new MiB</text>']
    for i, b in enumerate(branches):
        y = 126 + i * 54
        obs = b.actual_ttft_ns * (right - left) / limit
        pred = left + b.nominal_ttft_ns * (right - left) / limit
        body += [f'<text x="18" y="{y + 5}">{escape(b.label)}</text>',
                 f'<rect x="{left}" y="{y - 8}" width="{obs:.3f}" height="16" fill="#09704f"/>',
                 f'<path d="M{pred:.3f} {y-7}l7 7-7 7-7-7Z" fill="#1b529b" stroke="#fff"/>',
                 f'<text x="712" y="{y + 5}">{ms(b.actual_ttft_ns)} / {ms(b.nominal_ttft_ns)} · {b.new_bytes / MIB:g}</text>']
    y = 126 + (len(branches) - 1) * 54 + 25
    body += [axis(left, right, y, limit, steps, MS),
             f'<text x="18" y="{y+50}">Fastest measured: {" / ".join(f"{b.worker}/{b.cut}" for b in branches if b.actual_ttft_ns == min(observed))}.</text>']
    if trace:
        ref = next(b for b in branches if b.reference)
        note = (f"Same-history alternatives under nominal continuation. "
                f"Reference cohort: {ref.cohort_on_time}/{ref.cohort_offered} on time.")
    else:
        note = "Only B cuts are measured. A is still busy. The endpoints tie at 90 ms."
    body.append(f'<text x="18" y="{y+76}">{note}</text>')
    return svg(title, "Comparison of observed and forecast first token times by measured cut.", y + 94, "".join(body))


def csv_text(rows):
    out = io.StringIO(newline="")
    writer = csv.DictWriter(out, fieldnames=rows[0].keys(), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return out.getvalue()


def render(branches, revision):
    hand, trace = ([b for b in branches if b.case == c] for c in ("hand", "trace"))

    def fastest(rows):
        best = min(b.actual_ttft_ns for b in rows)
        return ", ".join(b.label for b in rows if b.actual_ttft_ns == best)

    def cache(full, resident):
        return '<i class="resident"></i>' * resident + '<i></i>' * (full - resident) + '<i class="tail"></i>'

    values = {"REVISION": escape(revision), "HAND_A": cache(4, 4), "HAND_B": cache(4, 0),
              "TRACE_A": cache(14, 12), "TRACE_B": cache(14, 14)}
    for case, rows in [("HAND", hand), ("TRACE", trace)]:
        values.update({f"{case}_RADIOS": radios(rows), f"{case}_FASTEST": escape(fastest(rows)),
                       f"{case}_RESULTS": "\n".join(result(b) for b in rows)})
    html = (ROOT / "experiments/microscope.html").read_text(encoding="utf-8")
    for key, value in values.items():
        html = html.replace(f"@@{key}@@", value)
    require("@@" not in html, "unknown microscope template marker")
    summaries, events = [], []
    for b in branches:
        row = asdict(b)
        row.pop("events")
        row["gained_ids"] = " ".join(map(str, b.gained_ids))
        row["lost_ids"] = " ".join(map(str, b.lost_ids))
        summaries.append({"revision": revision, **row})
        events.extend({"revision": revision, "config": b.config, "config_sha256": b.config_sha256,
                       "case": b.case, "focal_id": b.request_id, "branch_worker": b.worker,
                       "cut": b.cut, "arrival_ns": b.arrival_ns, **asdict(event)} for event in b.events)
    return {"index.html": html, "hand.svg": fallback(hand), "trace.svg": fallback(trace),
            "branches.csv": csv_text(summaries), "timeline.csv": csv_text(events)}


def command(*args):
    return subprocess.run(args, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8").stdout


def build(output):
    if output.exists() or output.is_symlink():
        raise ValueError(f"output already exists: {output} (choose a fresh directory)")
    revision = command("git", "rev-parse", "HEAD").strip()
    if command("git", "status", "--porcelain", "--untracked-files=normal", "--",
               "src/", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "data/", "profiles/a100.csv", CONFIG):
        revision += " (replay inputs/source differ from HEAD)"
    require(hashlib.sha256((ROOT / CONFIG).read_bytes()).hexdigest() == CONFIG_SHA256,
            f"{CONFIG}: does not match the pinned 1076 fixture")
    cargo = ("cargo", "run", "--quiet", "--release", "--locked", "--")
    raw = {"hand-measured.csv": command(*cargo, "prefix-oracle", "--with-neighbor"),
           "hand-scores.csv": command(*cargo, "prefix-oracle", "--scores"),
           "inspect-1076.json": command(*cargo, *INSPECT_ARGS)}
    branches = hand_branches(raw["hand-measured.csv"], raw["hand-scores.csv"])
    branches += trace_branches(raw["inspect-1076.json"])
    files = raw | render(branches, revision)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".microscope-") as temp:
        bundle = Path(temp) / "bundle"
        bundle.mkdir()
        for name, contents in files.items():
            (bundle / name).write_text(contents, encoding="utf-8", newline="\n")
        if output.exists() or output.is_symlink():
            raise ValueError(f"output already exists: {output}")
        bundle.rename(output)  # publish the complete bundle on the same volume
    print(f"Open {output / 'index.html'} (standalone); SVG and CSV fallbacks are alongside it.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="fresh destination directory")
    args = parser.parse_args()
    try:
        build(args.output)
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
        sys.exit(f"microscope: {exc}")


if __name__ == "__main__":
    main()
