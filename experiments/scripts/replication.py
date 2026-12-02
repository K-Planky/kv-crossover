#!/usr/bin/env python3
"""Verify the frozen held-out replication replay against both sources and publish paired tables and SVG."""
import argparse
import csv
import hashlib
import json
import statistics
import tempfile
import tomllib
from pathlib import Path

NS_PER_MS = 1_000_000
TRACES = ("conversation", "toolagent")
POLICIES = ("nominal", "aware")
FUNNEL = ("remote_plan", "contested", "exposed", "flip")
BLOCKS = [(b, b + 30_000, b + 90_000, b + 120_000)
          for b in range(300_000, 3_420_000, 120_000)]
TARGETS = (1_000 * NS_PER_MS, 100 * NS_PER_MS)
USEFUL_GAIN = 0.1


def require(ok, message):
    if not ok:
        raise ValueError(message)


def verified_file(parent, entry):
    path = parent / entry["path"]
    raw = path.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == entry["sha256"], f"{path}: SHA-256 mismatch")
    return path, raw


def source(parent, entry):
    _, raw = verified_file(parent, entry)
    rows = {}
    last_ms = None
    for i, line in enumerate(raw.splitlines(), 1):
        r = json.loads(line)
        last_ms = r["timestamp"]
        inp, out = r["input_length"], r["output_length"]
        if inp > 0 and out > 0 and inp + out <= 8192:
            rows[i] = (last_ms, out)
    require(last_ms == 3_536_999, "last source tick disagrees with v1 registration")
    return rows


def normalize(run, expected, origin_ms):
    """Validate the full feed and translate all ledger ticks before any joins."""
    ledger = run["ledger"]
    require([i for i, _ in ledger] == list(expected), "missing, extra or reordered ledger IDs")
    rows = {}
    offset = origin_ms * NS_PER_MS
    for i, row in ledger:
        tick_ms, output = expected[i]
        tick = row["arrival_ns"] + offset
        require(tick == tick_ms * NS_PER_MS, f"request {i}: wrong arrival tick")
        first, last = (row[k] + offset if row[k] is not None else None
                       for k in ("first_ns", "last_ns"))
        n, status, placement = (row[k] for k in ("emitted", "status", "placement"))
        require(status in ("completed", "rejected", "decode_capacity_failure")
                and (placement is None) == (status == "rejected")
                and 0 <= n <= output and (status == "completed") == (n == output)
                and (status != "rejected" or n == 0), f"request {i}: invalid completion accounting")
        require((first is last is None) if n == 0 else
                (first is not None and last is not None and tick < first <= last
                 and (n == 1) == (first == last)), f"request {i}: invalid token ticks")
        ttft = first - tick if n else None
        miss_ttft = ttft is None or ttft > TARGETS[0]
        miss_tpot = n >= 2 and (last - first) > TARGETS[1] * (n - 1)
        rows[i] = dict(row, arrival_ns=tick, first_ns=first, last_ns=last, ttft=ttft,
                       miss_ttft=miss_ttft, miss_tpot=miss_tpot,
                       on_time=status == "completed" and not (miss_ttft or miss_tpot))
    return rows


def label(winner):
    if winner is None:
        return {}
    action = winner["action"]
    return dict(worker=winner["worker"], action=action["kind"],
                total_prefix_blocks=action.get("prefix_blocks"),
                predicted_ttft_ns=winner["predicted_ttft_ns"])


def unpack(pair, expected, trace, protocol, reset_block, origin_ms, block_of):
    require(pair["origin_ms"] == origin_ms, "wrong clock origin")
    nominal, aware = (normalize(pair[p], expected, origin_ms) for p in POLICIES)
    opportunities = pair["opportunities"]
    require([i for i, _ in opportunities] == list(expected), "missing or reordered diagnostics")
    opportunities = dict(opportunities)
    log = []
    for i, o in opportunities.items():
        selected, shadow = ([w["worker"], w["action"]] if w else None
                            for w in (o["nominal"], o["aware"]))
        o["flip"] = selected != shadow
        require(o["flip"] <= o["exposed"] <= o["contested"] <= o["remote_plan"]
                and o["contested"] == nominal[i]["contested"]
                and selected == nominal[i]["placement"], f"request {i}: invalid diagnostic")
        flags = {k: o[k] for k in FUNNEL}
        winners = {f"{p}_{field}": value for p in POLICIES
                   for field, value in label(o[p]).items()}
        log.append(dict(trace=trace, protocol=protocol, reset_block=reset_block,
                        request_id=i, source_ns=nominal[i]["arrival_ns"],
                        measured_block=block_of.get(i), **flags, **winners))
    difference = next(([r["arrival_ns"], i] for i, r in nominal.items()
                       if r["placement"] != aware[i]["placement"]), None)
    require(difference == pair["first_difference_source_ns_and_id"], "wrong first difference")
    tick, rid = difference or (None, None)
    run = dict(trace=trace, protocol=protocol, reset_block=reset_block, origin_ms=origin_ms,
               feed_arrivals=len(expected), first_difference_source_ns=tick,
               first_difference_request_id=rid, first_difference_measured_block=block_of.get(rid),
               **{f"{p}_delivered_bytes": pair[p]["delivered_bytes"] for p in POLICIES})
    return nominal, aware, opportunities, run, log


def calibration(samples):
    # Include every token recipient (even a partial response), never impute missing TTFT.
    errors = [pred - actual for pred, actual in samples if actual is not None]
    high = sum(e > 0 for e in errors)
    return dict(with_first_token=len(errors), without_first_token=len(samples) - len(errors),
                median_signed_error_ms=statistics.median(errors) / NS_PER_MS if errors else None,
                overpredicted=high, overpredicted_fraction=high / len(errors) if errors else None)


def changes(before, after):
    return sorted(after - before), sorted(before - after)


def cohort(ids, nominal, aware, opportunities, seconds):
    offered = len(ids)
    row = dict(offered=offered, measure_seconds=seconds)
    on_time = []
    for policy, ledger in zip(POLICIES, (nominal, aware), strict=True):
        rows = [ledger[i] for i in ids]
        good = {i for i in ids if ledger[i]["on_time"]}
        on_time.append(good)
        row.update({f"{policy}_on_time": len(good), f"{policy}_goodput_rps": len(good) / seconds,
                    f"{policy}_ttft_misses": sum(r["miss_ttft"] for r in rows),
                    f"{policy}_tpot_misses": sum(r["miss_tpot"] for r in rows),
                    f"{policy}_incomplete": sum(r["status"] != "completed" for r in rows)})
    gained, lost = changes(*on_time)
    row.update(gained=len(gained), lost=len(lost), delta_goodput_rps=(len(gained) - len(lost)) / seconds)
    for flag in FUNNEL:
        n = sum(opportunities[i][flag] for i in ids)
        row.update({flag: n, f"{flag}_fraction": n / offered if offered else None})
    samples = []
    for i in ids:
        actual, winner = nominal[i]["ttft"], opportunities[i]["nominal"]
        require(actual is None or winner is not None, f"request {i}: token without nominal prediction")
        samples.append((winner["predicted_ttft_ns"] if winner else None, actual))
    return dict(row, **calibration(samples)), gained, lost, on_time


def collect(raw, config_path):
    config = config_path.read_bytes()
    require(raw["registration_sha256"] == hashlib.sha256(config).hexdigest(), "registration mismatch")
    config = tomllib.loads(config.decode())
    baseline, settings = verified_file(config_path.parent, config["baseline"])
    settings = tomllib.loads(settings.decode())
    require((raw["ttft_target_ns"], raw["tpot_target_ns"]) == TARGETS, "wrong targets")
    require([(b["reset_ms"], *b["measure_ms"], b["feed_end_ms"]) for b in raw["blocks"]] == BLOCKS,
            "wrong block bounds")
    require([t["trace"] for t in raw["traces"]] == list(TRACES), "missing or reordered traces")
    windows, pooled, runs, logs, history, changed_ids = ([] for _ in range(6))
    for trace_run in raw["traces"]:
        trace = trace_run["trace"]
        arrivals = source(baseline.parent, settings["mooncake"][trace])
        cohorts = [[i for i, (ms, _) in arrivals.items() if a <= ms < b]
                   for _, a, b, _ in BLOCKS]
        block_of = {i: n for n, ids in enumerate(cohorts, 1) for i in ids}
        reset = trace_run["reset"]
        require(len(reset) == len(BLOCKS), f"{trace}: missing reset block")
        reset_on_time = []
        for protocol in ("reset", "continuous"):
            tables = ({}, {}, {})  # two absolute-time ledgers and the nominal diagnostic
            if protocol == "continuous":
                *tables, run, log = unpack(trace_run["continuous"], arrivals, trace, protocol,
                                           None, 0, block_of)
                runs.append(run)
                logs.extend(log)
            window_deltas = []
            for n, ((start, a, b, end), ids) in enumerate(zip(BLOCKS, cohorts, strict=True), 1):
                try:
                    if protocol == "reset":
                        feed = {i: v for i, v in arrivals.items() if start <= v[0] < end}
                        *parts, run, log = unpack(reset[n - 1], feed, trace, protocol, n, start, block_of)
                        runs.append(run)
                        logs.extend(log)
                        for table, part in zip(tables, parts, strict=True):
                            table.update(part)
                    row, gained, lost, successes = cohort(ids, *tables, (b - a) / 1000)
                except (KeyError, ValueError) as e:
                    raise ValueError(f"{trace} {protocol} block {n}: {e}") from e
                windows.append(dict(trace=trace, protocol=protocol, block=n, start_ms=a, end_ms=b, **row))
                window_deltas.append(row["delta_goodput_rps"])
                for tag, changed in (("gained", gained), ("lost", lost)):
                    changed_ids.extend(dict(trace=trace, protocol=protocol, block=n, change=tag,
                                            request_id=i, source_ms=arrivals[i][0]) for i in changed)
                if protocol == "reset":
                    reset_on_time.append(successes)
                else:
                    counts = {}
                    for p, before, after in zip(POLICIES, reset_on_time[n - 1], successes, strict=True):
                        gains, losses = changes(before, after)
                        counts.update({f"{p}_gained": len(gains), f"{p}_lost": len(losses)})
                    history.append(dict(trace=trace, block=n, offered=len(ids), **counts))
            row, *_ = cohort(block_of, *tables, sum((b - a) / 1000 for _, a, b, _ in BLOCKS))
            pooled.append(dict(trace=trace, protocol=protocol, **row,
                               min_block_delta_rps=min(window_deltas), max_block_delta_rps=max(window_deltas),
                               blocks_negative=sum(x < 0 for x in window_deltas),
                               blocks_zero=sum(x == 0 for x in window_deltas),
                               blocks_positive=sum(x > 0 for x in window_deltas),
                               reaches_useful_gain=row["delta_goodput_rps"] >= USEFUL_GAIN))
    return windows, pooled, runs, logs, history, changed_ids


def render(windows):
    from xml.sax.saxutils import escape

    font = "system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif"
    width, height = 980, 464
    plot_left, plot_right = 226, 756
    step = (plot_right - plot_left) / 25.0
    limit = max(USEFUL_GAIN, *(abs(r["delta_goodput_rps"]) for r in windows))
    half_h = 20.0

    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
        '<title id="title">Held-out replication block deltas: aware minus nominal goodput</title>',
        '<desc id="desc">Paired aware minus nominal on-time goodput across 26 matched 60 s cohorts per series on the '
        'qualified A100 trace subset at 1x speed for Conversation and Tool/agent under Reset and Continuous histories. '
        'Dashed lines mark the plus or minus 0.1 requests/s useful-gain scale.</desc>',
        f'<rect width="{width}" height="{height}" rx="12" fill="#ffffff"/>',
        f'<rect x="0.75" y="0.75" width="{width - 1.5}" height="{height - 1.5}" rx="11.25" '
        'fill="none" stroke="#dce4ee" stroke-width="1.5"/>',
        f'<g font-family="{font}">',
    ]

    def text(x, y, s, size=12, weight=400, fill="#334155", anchor="start"):
        out.append(
            f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
            f'fill="{fill}" text-anchor="{anchor}">{escape(s)}</text>'
        )

    text(28, 36, "Held-out replication at 1x: aware minus nominal goodput (req/s)", 20, 700, "#0f172a")
    text(28, 57, "Qualified A100 trace subset (serial / longest) · 26 matched 60 s cohorts/series · +/-0.1 req/s useful-gain scale",
         12.5, 500, "#475569")

    # Compact top legend
    ly = 80
    for cx, col, lbl in ((34, "#0f766e", "Gain (> 0)"), (122, "#475569", "Tie (= 0)"), (202, "#c2410c", "Loss (< 0)")):
        out.append(f'<circle cx="{cx}" cy="{ly - 4}" r="4.2" fill="{col}"/>')
        text(cx + 10, ly, lbl, 11.5, 500, "#475569")
    out.append(f'<line x1="292" y1="{ly - 4}" x2="318" y2="{ly - 4}" stroke="#c2410c" stroke-width="1.5" stroke-dasharray="4 3" stroke-opacity="0.7"/>')
    text(325, ly, "+/-0.1 req/s useful-gain scale", 11.5, 500, "#475569")
    out.append(f'<line x1="518" y1="{ly - 4}" x2="544" y2="{ly - 4}" stroke="#64748b" stroke-width="1.4"/>')
    text(551, ly, "Zero difference", 11.5, 500, "#475569")

    trace_meta = {
        "conversation": ("Conversation", "#1d4ed8"),
        "toolagent": ("Tool/agent", "#c2410c"),
    }
    proto_meta = {
        "reset": "Reset history",
        "continuous": "Continuous history",
    }

    series = [(t, p) for t in TRACES for p in ("reset", "continuous")]
    for j, (trace, protocol) in enumerate(series):
        card_y = 94 + j * 80
        card_h = 70
        center = card_y + card_h / 2.0
        t_name, t_accent = trace_meta.get(trace, (trace, "#334155"))
        p_name = proto_meta.get(protocol, protocol)

        out.append(f'<rect x="24" y="{card_y}" width="932" height="{card_h}" rx="8" fill="#f8fafc" stroke="#dce4ee" stroke-width="1"/>')
        out.append(f'<rect x="24" y="{card_y}" width="4.5" height="{card_h}" rx="2.25" fill="{t_accent}"/>')

        # Left title block
        text(40, center - 4, t_name, 13.5, 700, "#0f172a")
        text(40, center + 14, p_name, 11.5, 500, "#64748b")

        # Vertical tick guides inside panel
        for n in (1, 5, 10, 15, 20, 26):
            gx = plot_left + (n - 1) * step
            out.append(f'<line x1="{gx:.2f}" y1="{card_y + 10}" x2="{gx:.2f}" y2="{card_y + card_h - 10}" '
                       'stroke="#e2e8f0" stroke-width="1"/>')

        # Horizontal reference lines (-0.1, 0, +0.1)
        for value in (-USEFUL_GAIN, 0, USEFUL_GAIN):
            y = center - value / limit * half_h
            if value == 0:
                out.append(f'<line x1="{plot_left - 12}" y1="{y:.2f}" x2="{plot_right + 12}" y2="{y:.2f}" '
                           'stroke="#64748b" stroke-width="1.4"/>')
                text(plot_left - 18, y + 3.5, "0", 10.5, 600, "#475569", "end")
            else:
                out.append(f'<line x1="{plot_left - 12}" y1="{y:.2f}" x2="{plot_right + 12}" y2="{y:.2f}" '
                           'stroke="#c2410c" stroke-width="1.2" stroke-dasharray="4 3" stroke-opacity="0.55"/>')
                text(plot_left - 18, y + 3.5, f"{value:+.1f}", 10, 500, "#64748b", "end")

        rows = [r for r in windows if (r["trace"], r["protocol"]) == (trace, protocol)]
        for r in rows:
            x = plot_left + (r["block"] - 1) * step
            value = r["delta_goodput_rps"]
            y = center - value / limit * half_h
            color = "#0f766e" if value > 0 else "#c2410c" if value < 0 else "#475569"
            out.append(
                f'<circle cx="{x:.2f}" cy="{y:.2f}" r="4.2" fill="{color}" stroke="#ffffff" stroke-width="1.2">'
                f'<title>{escape(t_name)} ({escape(p_name)}) block {r["block"]}: {value:+.6f} req/s; '
                f'{r["gained"]} gained, {r["lost"]} lost</title></circle>'
            )

        # Right-side summary callout pill
        flips = sum(1 for r in rows if r["gained"] > 0 or r["lost"] > 0)
        total_sec = sum(r["measure_seconds"] for r in rows)
        pooled_delta = sum(r["gained"] - r["lost"] for r in rows) / total_sec if total_sec else 0.0
        delta_txt = "0.000 delta" if flips == 0 and pooled_delta == 0 else f"{pooled_delta:+.3f} delta"
        callout = f"{flips}/{len(rows)} flips · {delta_txt}"
        pill_col = "#475569" if flips == 0 else ("#0f766e" if pooled_delta > 0 else "#c2410c")
        pill_bg = "#ffffff" if flips == 0 else ("#f0fdfa" if pooled_delta > 0 else "#fff7ed")
        pill_bd = "#dce4ee" if flips == 0 else ("#99f6e4" if pooled_delta > 0 else "#fdba74")
        out.append(f'<rect x="782" y="{center - 15:.2f}" width="160" height="30" rx="15" '
                   f'fill="{pill_bg}" stroke="{pill_bd}" stroke-width="1"/>')
        text(862, center + 4, callout, 11.5, 600, pill_col, "middle")

    # Shared x-axis ticks and label
    for n in (1, 5, 10, 15, 20, 26):
        gx = plot_left + (n - 1) * step
        text(gx, 426, str(n), 11.5, 500, "#64748b", "middle")
    text((plot_left + plot_right) / 2.0, 448, "Registered 60 s cohort block (source-time order)", 12.5, 600, "#334155", "middle")
    return "\n".join([*out, "</g></svg>", ""])


def write_csv(path, rows, fields):
    with path.open("w", newline="") as f:
        writer = csv.DictWriter(f, fields)
        writer.writeheader()
        writer.writerows(rows)


def check_burst(path):
    def read(name):
        with (path / name).open(newline="") as f:
            return list(csv.DictReader(f))

    ledger = {r["request_id"]: r for r in read("toolagent-1-120000-nominal.csv")}
    winners = [r for r in read("burst-nominal-scores.csv")
               if r["forecast"] == "Nominal" and r["forecast_winner"] == "true"]
    samples = []
    for s in winners:
        r = ledger[s["request_id"]]
        require(s["time_ns"] == r["arrival_ns"], "burst prediction tick differs from ledger")
        samples.append((int(s["ttft_ns"]), int(r["first_token_ns"]) - int(r["arrival_ns"])))
    stats = calibration(samples)
    require(stats["with_first_token"] == stats["overpredicted"] == 31
            and len({s["request_id"] for s in winners}) == 31
            and stats["median_signed_error_ms"] == 12917.253137
            and abs(statistics.median(p / a for p, a in samples) - 12.08) < 0.01,
            "31-winner primary burst calibration fixture disagrees")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("audit_json", type=Path)
    parser.add_argument("output_dir", type=Path, help="must not exist; parent must exist")
    parser.add_argument(
        "--config",
        type=Path,
        default=Path(__file__).resolve().parents[1] / "followup-v1.toml",
    )
    parser.add_argument("--check-burst", type=Path, metavar="PAPER_DIR",
                        help="also check the existing 31 nominal burst winners (not a held-out cohort)")
    args = parser.parse_args()
    try:
        require(not args.output_dir.exists() and not args.output_dir.is_symlink(),
                f"{args.output_dir}: output already exists")
        windows, pooled, runs, logs, history, ids = collect(json.loads(args.audit_json.read_text()), args.config)
        if args.check_burst:
            check_burst(args.check_burst)
        with tempfile.TemporaryDirectory(dir=args.output_dir.parent) as temp:
            report = Path(temp) / "report"
            report.mkdir()
            for name, rows in (("windows", windows), ("pooled", pooled), ("runs", runs), ("history", history)):
                write_csv(report / f"{name}.csv", rows, list(rows[0]))
            fields = ["trace", "protocol", "reset_block", "request_id", "source_ns", "measured_block", *FUNNEL]
            fields += [f"{p}_{key}" for p in POLICIES
                       for key in ("worker", "action", "total_prefix_blocks", "predicted_ttft_ns")]
            write_csv(report / "opportunities.csv", logs, fields)
            write_csv(report / "changed-ids.csv", ids,
                      ["trace", "protocol", "block", "change", "request_id", "source_ms"])
            (report / "paired-deltas.svg").write_text(render(windows), encoding="utf-8")
            report.rename(args.output_dir)
        print(f"Verified {len(runs) * 2} runs and {len(windows)} policy-paired cohorts")
    except (OSError, ValueError, KeyError, TypeError, IndexError) as e:
        parser.exit(1, f"replication: {e}\n")


if __name__ == "__main__":
    main()
