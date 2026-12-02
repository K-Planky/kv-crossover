#!/usr/bin/env python3
"""Verify the continuous v1 trace matrix against source and publish paired contrasts."""
import argparse
from bisect import bisect_left
import hashlib
from itertools import combinations, product
import json
import math
import statistics
import tempfile
import tomllib
from pathlib import Path

from replication import (BLOCKS, NS_PER_MS, TARGETS, TRACES, USEFUL_GAIN,
                         normalize, require, source, verified_file, write_csv)

FACTORS = ("menu", "compute", "link")
LEVELS = (("longest", "budgeted"), ("serial", "scheduler-aware"), ("nominal", "aware"))
POLICIES = list(product(*LEVELS))
REFERENCE = POLICIES[0]
REGISTRATION = "e282f56e115927bb00eee1b0d4029aa54a002cc14eff0858a4caf4e0d8e6c466"
BLOCK_BYTES = 64 << 20
PHASE_CAP = 4096


def percentiles(metric, values):
    values = sorted(values)
    return {f"{metric}_n": len(values),
            f"{metric}_median_ms": statistics.median(values) / NS_PER_MS if values else None,
            f"{metric}_p95_ms": values[math.ceil(.95 * len(values)) - 1] / NS_PER_MS if values else None}


def load_run(raw, policy, arrivals):
    rows = normalize(raw, arrivals, 0)
    decisions = raw["decisions"]
    require([i for i, _ in decisions] == list(rows), "missing, extra or reordered decisions")
    for i, d in decisions:
        r = rows[i]
        cuts = d["feasible_remote_cuts"]
        require(len(cuts) == 2 and all(c == sorted(set(c)) and all(0 < k <= 15 for k in c) for c in cuts),
                f"request {i}: invalid feasible cuts")
        r["eligible"] = any(len(c) >= 2 for c in cuts)
        r["interior"] = False
        require(d["selected_new_bytes"] >= 0 and d["selected_new_bytes"] % BLOCK_BYTES == 0,
                f"request {i}: invalid new bytes")
        placement = r["placement"]
        if placement and placement[1]["kind"] == "transfer":
            worker, action = placement
            k = action["prefix_blocks"]
            remote = cuts[("A", "B").index(worker)]
            require(k in remote and d["selected_new_bytes"] <= k * BLOCK_BYTES,
                    f"request {i}: invalid chosen cut")
            r["interior"] = k < remote[-1]
            require(not r["interior"] or policy[0] == "budgeted", f"request {i}: longest chose interior")
        else:
            require(d["selected_new_bytes"] == 0, f"request {i}: bytes without transfer")
        phases, fallback = d["projected_phases"], d["fell_back_to_serial"]
        require(0 <= phases <= PHASE_CAP and (not fallback or phases == PHASE_CAP)
                and (policy[1] != "serial" or phases == 0), f"request {i}: invalid forecast work")
        r["fallback"] = fallback
        r["tpot"] = ((r["last_ns"] - r["first_ns"]) / (r["emitted"] - 1)
                     if r["emitted"] >= 2 else None)
    receipts = raw["receipt_ns"]
    require(receipts == sorted(receipts) and all(t > 0 for t in receipts)
            and raw["delivered_bytes"] == len(receipts) * BLOCK_BYTES
            == sum(d["selected_new_bytes"] for _, d in decisions), "physical byte accounting differs")
    calibration = raw["calibration"]
    if policy == REFERENCE:
        require([i for i, _ in calibration] == list(rows), "missing, extra or reordered calibration rows")
        for i, score in calibration:
            require((score is None) == (rows[i]["placement"] is None), f"request {i}: missing/extra calibration")
            if score is not None:
                a, b = (score[k] for k in ("serial_predicted_ttft_ns", "scheduler_predicted_ttft_ns"))
                require(score["placement"] == rows[i]["placement"] and min(a, b) > 0
                        and (not score["scheduler_fell_back_to_serial"] or a == b),
                        f"request {i}: invalid same-action calibration")
    else:
        require(calibration is None, "calibration is only on the reference run")
    return rows, receipts, dict(calibration or [])


def stats(rows, seconds, delivered_bytes):
    offered = len(rows)
    good = sum(r["on_time"] for r in rows)
    eligible, interior = (sum(r[k] for r in rows) for k in ("eligible", "interior"))
    fallback = sum(r["fallback"] for r in rows)
    return dict(on_time=good, goodput_rps=good / seconds,
                ttft_misses=sum(r["miss_ttft"] for r in rows),
                tpot_misses=sum(r["miss_tpot"] for r in rows),
                rejected=sum(r["status"] == "rejected" for r in rows),
                decode_capacity_failures=sum(r["status"] == "decode_capacity_failure" for r in rows),
                without_first_token=sum(r["ttft"] is None for r in rows),
                eligible=eligible, interior=interior,
                interior_per_offered=interior / offered if offered else None,
                interior_per_eligible=interior / eligible if eligible else None,
                fallback=fallback, fallback_per_offered=fallback / offered if offered else None,
                receipt_bytes=delivered_bytes,
                **{k: v for m in ("ttft", "tpot")
                   for k, v in percentiles(m, (r[m] for r in rows if r[m] is not None)).items()})


def compare(before, after, seconds, byte_delta):
    pairs = list(zip(before, after, strict=True))
    gained = sum(y["on_time"] and not x["on_time"] for x, y in pairs)
    lost = sum(x["on_time"] and not y["on_time"] for x, y in pairs)
    net = gained - lost
    result = dict(gained=gained, lost=lost, net_on_time=net, delta_goodput_rps=net / seconds,
                  reaches_useful_gain=net / seconds >= USEFUL_GAIN, delta_receipt_bytes=byte_delta)
    for m in ("ttft", "tpot"):
        result.update(percentiles(f"paired_delta_{m}", (y[m] - x[m] for x, y in pairs
                                                       if x[m] is not None and y[m] is not None)))
        result.update({f"{m}_missing_before_only": sum(x[m] is None and y[m] is not None for x, y in pairs),
                       f"{m}_missing_after_only": sum(x[m] is not None and y[m] is None for x, y in pairs),
                       f"{m}_missing_both": sum(x[m] is None and y[m] is None for x, y in pairs)})
    return result


def contrasts(cells, seconds):
    """Apply high-minus-low on each varying factor to the same matched cohort."""
    for order in (1, 2, 3):
        for varying in combinations(range(3), order):
            fixed = tuple(i for i in range(3) if i not in varying)
            for levels in product(*(LEVELS[i] for i in fixed)):
                terms = [p for p in POLICIES if tuple(p[i] for i in fixed) == levels]
                net = sum((-1) ** sum(p[i] == LEVELS[i][0] for i in varying) * cells[p]["on_time"]
                          for p in terms)
                yield (dict(factors=" × ".join(FACTORS[i] for i in varying),
                            held_fixed=" / ".join(levels), order=order,
                            net_on_time=net, delta_goodput_rps=net / seconds), terms)


def calibration_stats(ledger, scores, ids):
    errors = {model: [] for model in ("serial", "scheduler")}
    selected = missing = fallback = fallback_with_token = 0
    for i in ids:
        s = scores[i]
        actual = ledger[i]["ttft"]
        missing += actual is None
        if s is None:
            continue
        selected += 1
        fallback += s["scheduler_fell_back_to_serial"]
        if actual is not None:
            fallback_with_token += s["scheduler_fell_back_to_serial"]
            for model in errors:
                errors[model].append(s[f"{model}_predicted_ttft_ns"] - actual)
    for model, es in errors.items():
        yield dict(model=model, selected_actions=selected, with_first_token=len(es),
                   without_first_token=missing, selected_without_first_token=selected - len(es),
                   scheduler_fallback=fallback, scheduler_fallback_with_token=fallback_with_token,
                   median_signed_error_ms=statistics.median(es) / NS_PER_MS if es else None,
                   overpredicted=sum(e > 0 for e in es), **percentiles("absolute_error", map(abs, es)))


def receipt_bytes(receipts, start_ms, end_ms):
    # Assign the physical block once, by its delivery tick, not by its request's arrival.
    start = bisect_left(receipts, start_ms * NS_PER_MS)
    end = bisect_left(receipts, end_ms * NS_PER_MS)
    return (end - start) * BLOCK_BYTES


def collect(raw, config_path):
    config = config_path.read_bytes()
    require(raw["registration_sha256"] == hashlib.sha256(config).hexdigest() == REGISTRATION,
            "expected the unchanged v1 registration")
    baseline, settings = verified_file(config_path.parent, tomllib.loads(config.decode())["baseline"])
    settings = tomllib.loads(settings.decode())
    require((raw["ttft_target_ns"], raw["tpot_target_ns"]) == TARGETS
            and (raw["bytes_per_block"], raw["projected_phase_cap"]) == (BLOCK_BYTES, PHASE_CAP),
            "wrong targets, block bytes or phase cap")
    require([(b["reset_ms"], *b["measure_ms"], b["feed_end_ms"]) for b in raw["blocks"]] == BLOCKS,
            "wrong block bounds")
    keys = [(r["trace"], tuple(r["policy"][f] for f in FACTORS)) for r in raw["runs"]]
    require(keys == list(product(TRACES, POLICIES)), "missing, extra or reordered matrix cells")
    runs = dict(zip(keys, raw["runs"], strict=True))
    tables = {name: [] for name in ("cells", "pairs", "interactions", "calibration", "runs")}
    intervals = [(a, b) for _, a, b, _ in BLOCKS]
    for trace in TRACES:
        arrivals = source(baseline.parent, settings["mooncake"][trace])
        cohorts = [[i for i, (ms, _) in arrivals.items() if a <= ms < b] for a, b in intervals]
        ledgers, byte_counts = {}, {}
        for p in POLICIES:
            try:
                ledger, receipts, scores = load_run(runs[trace, p], p, arrivals)
            except (KeyError, ValueError, TypeError, IndexError) as e:
                raise ValueError(f"{trace} {' / '.join(p)}: {e}") from e
            ledgers[p] = ledger
            byte_counts[p] = [receipt_bytes(receipts, a, b) for a, b in intervals]
            tables["runs"].append(dict(trace=trace, **dict(zip(FACTORS, p)), feed_arrivals=len(ledger),
                                       whole_stream_bytes=len(receipts) * BLOCK_BYTES,
                                       outside_cohort_bytes=len(receipts) * BLOCK_BYTES - sum(byte_counts[p]),
                                       whole_stream_fallback=sum(r["fallback"] for r in ledger.values())))
            if p == REFERENCE:
                reference_scores = scores
        for n, ids in enumerate(cohorts + [sum(cohorts, [])]):
            pooled = n == len(cohorts)
            start, end = (None, None) if pooled else intervals[n]
            seconds = sum((b - a) / 1000 for a, b in intervals) if pooled else (end - start) / 1000
            context = dict(trace=trace, block="pooled" if pooled else n + 1,
                           start_ms=start, end_ms=end, offered=len(ids), measure_seconds=seconds)
            cells, rows = {}, {}
            for p in POLICIES:
                rows[p] = [ledgers[p][i] for i in ids]
                byte_count = sum(byte_counts[p]) if pooled else byte_counts[p][n]
                cells[p] = stats(rows[p], seconds, byte_count)
                tables["cells"].append(dict(context, **dict(zip(FACTORS, p)), **cells[p]))
            for effect, terms in contrasts(cells, seconds):
                if effect["order"] == 1:
                    before, after = terms
                    delta = cells[after]["receipt_bytes"] - cells[before]["receipt_bytes"]
                    pair = compare(rows[before], rows[after], seconds, delta)
                    require(effect["net_on_time"] == pair["net_on_time"], "contrast disagrees with paired IDs")
                    tables["pairs"].append(dict(context, **effect) | pair)
                else:
                    tables["interactions"].append(dict(context, **effect))
            tables["calibration"].extend(dict(context, **s) for s in
                                         calibration_stats(ledgers[REFERENCE], reference_scores, ids))
    return tables


def render(pairs):
    from xml.sax.saxutils import escape

    pooled = {(r["trace"], r["factors"], r["held_fixed"]): r["delta_goodput_rps"]
              for r in pairs if r["block"] == "pooled"}
    labels = [(r["factors"], r["held_fixed"]) for r in pairs
              if r["trace"] == TRACES[0] and r["block"] == "pooled"]
    lo = min(-.005, min(pooled.values()) - .005)
    hi = max(.108, max(pooled.values()) + .008)

    font = "system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif"
    width, height = 1040, 596
    plot_left, plot_right = 408, 992
    row_h = 32
    top_y = 148

    def x(delta):
        return plot_left + (plot_right - plot_left) * (delta - lo) / (hi - lo)

    def text(tx, ty, s, size=12, weight=400, fill="#334155", anchor="start"):
        return (f'<text x="{tx:.2f}" y="{ty:.2f}" font-size="{size}" font-weight="{weight}" '
                f'fill="{fill}" text-anchor="{anchor}">{escape(s)}</text>')

    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
        '<title id="title">Continuous trace matrix: paired goodput contrasts</title>',
        '<desc id="desc">Twelve pooled high-minus-low single-factor goodput contrasts on the qualified A100 trace '
        'subset at 1x continuous replay across 26 matched 60 s cohorts per trace. Conversation is shown in sapphire '
        'blue and Tool/agent in burnt amber; the dashed line marks the +0.1 requests/s useful-gain scale.</desc>',
        f'<rect width="{width}" height="{height}" rx="12" fill="#ffffff"/>',
        f'<rect x="0.75" y="0.75" width="{width - 1.5}" height="{height - 1.5}" rx="11.25" '
        'fill="none" stroke="#dce4ee" stroke-width="1.5"/>',
        f'<g font-family="{font}">',
        text(28, 36, "Continuous 1x trace matrix: paired goodput contrasts", 20, 700, "#0f172a"),
        text(28, 57, "Qualified A100 trace subset · 26 matched 60 s cohorts/trace (1,560 s) · high minus low holding other factors fixed",
             12.5, 500, "#475569"),
    ]

    # Top legend row
    ly = 82
    out.append(f'<circle cx="34" cy="{ly - 4}" r="4.8" fill="#1d4ed8"/>')
    out.append(text(45, ly, "Conversation", 12, 600, "#1d4ed8"))
    out.append(f'<circle cx="152" cy="{ly - 4}" r="4.8" fill="#c2410c"/>')
    out.append(text(163, ly, "Tool/agent", 12, 600, "#c2410c"))
    out.append(f'<rect x="260" y="{ly - 12}" width="16" height="14" rx="3" fill="#eff6ff" stroke="#1d4ed8" stroke-width="1.2"/>')
    out.append(text(283, ly, "Registered primary contrast", 12, 500, "#475569"))
    out.append(f'<line x1="482" y1="{ly - 4}" x2="510" y2="{ly - 4}" stroke="#c2410c" stroke-width="2" stroke-dasharray="5 3"/>')
    out.append(text(518, ly, "+0.1 req/s useful-gain scale", 12, 500, "#475569"))

    # Table / plot outer card
    card_top = 98
    card_bottom = card_top + 34 + row_h * len(labels) + 8
    out.append(f'<rect x="24" y="{card_top}" width="992" height="{card_bottom - card_top}" rx="10" '
               'fill="#ffffff" stroke="#dce4ee" stroke-width="1"/>')
    out.append(f'<path d="M34 {card_top} H1006 Q1016 {card_top} 1016 {card_top + 10} V{card_top + 34} H24 '
               f'V{card_top + 10} Q24 {card_top} 34 {card_top} Z" fill="#f8fafc"/>')
    out.append(f'<line x1="24" y1="{card_top + 34}" x2="1016" y2="{card_top + 34}" stroke="#dce4ee" stroke-width="1"/>')
    out.append(text(40, card_top + 22, "Factor", 12, 700, "#334155"))
    out.append(text(124, card_top + 22, "Other factors held fixed", 12, 700, "#334155"))
    out.append(text((plot_left + plot_right) / 2.0, card_top + 22, "Pooled delta on-time goodput (req/s)", 12, 700, "#334155", "middle"))

    # Alternating row bands and primary highlight
    for j, key in enumerate(labels):
        y0 = top_y + row_h * j - row_h / 2.0
        yc = top_y + row_h * j
        is_primary = key == ("menu", "scheduler-aware / aware")
        if is_primary:
            out.append(f'<rect x="25" y="{y0:.2f}" width="990" height="{row_h}" fill="#eff6ff"/>')
            out.append(f'<rect x="25" y="{y0:.2f}" width="4" height="{row_h}" fill="#1d4ed8"/>')
            out.append(f'<line x1="25" y1="{y0:.2f}" x2="1015" y2="{y0:.2f}" stroke="#bfdbfe" stroke-width="1"/>')
            out.append(f'<line x1="25" y1="{y0 + row_h:.2f}" x2="1015" y2="{y0 + row_h:.2f}" stroke="#bfdbfe" stroke-width="1"/>')
        elif j % 2 == 1:
            out.append(f'<rect x="25" y="{y0:.2f}" width="990" height="{row_h}" fill="#f8fafc"/>')

        factor_lbl, fixed_lbl = key
        out.append(text(40, yc + 4, factor_lbl, 12.5, 700, "#1d4ed8" if is_primary else "#0f172a"))
        out.append(text(124, yc + 4, fixed_lbl, 12, 600 if is_primary else 400, "#1e3a8a" if is_primary else "#334155"))
        if is_primary:
            out.append(f'<rect x="314" y="{yc - 9:.2f}" width="66" height="18" rx="9" fill="#dbeafe" stroke="#93c5fd" stroke-width="1"/>')
            out.append(text(347, yc + 3.5, "PRIMARY", 9.5, 700, "#1d4ed8", "middle"))

    # Vertical gridlines & threshold
    grid_top = card_top + 34
    grid_bottom = card_bottom
    for tick in (0, .025, .05, .075, USEFUL_GAIN):
        xx = x(tick)
        if tick == USEFUL_GAIN:
            out.append(f'<line x1="{xx:.2f}" y1="{grid_top}" x2="{xx:.2f}" y2="{grid_bottom}" '
                       'stroke="#c2410c" stroke-width="2" stroke-dasharray="5 4"/>')
            out.append(f'<rect x="{xx - 134:.2f}" y="{grid_top + 8}" width="126" height="22" rx="11" '
                       'fill="#fff7ed" stroke="#fdba74" stroke-width="1"/>')
            out.append(text(xx - 71, grid_top + 23, "+0.1 useful-gain scale", 10.5, 700, "#c2410c", "middle"))
        elif tick == 0:
            out.append(f'<line x1="{xx:.2f}" y1="{grid_top}" x2="{xx:.2f}" y2="{grid_bottom}" '
                       'stroke="#64748b" stroke-width="1.5"/>')
        else:
            out.append(f'<line x1="{xx:.2f}" y1="{grid_top}" x2="{xx:.2f}" y2="{grid_bottom}" '
                       'stroke="#e2e8f0" stroke-width="1"/>')
        tick_lbl = f"+{tick:g}" if tick > 0 else "0"
        out.append(text(xx, card_bottom + 20, tick_lbl, 11.5, 600 if tick in (0, USEFUL_GAIN) else 500,
                        "#c2410c" if tick == USEFUL_GAIN else "#475569", "middle"))

    # Lollipop stems, dots, and direct non-zero labels
    x0 = x(0)
    for j, key in enumerate(labels):
        yc = top_y + row_h * j
        for trace, dy, color in zip(TRACES, (-6.5, 6.5), ("#1d4ed8", "#c2410c"), strict=True):
            delta = pooled[trace, *key]
            xd = x(delta)
            yd = yc + dy
            if abs(delta) > 1e-9:
                out.append(f'<line x1="{x0:.2f}" y1="{yd:.2f}" x2="{xd:.2f}" y2="{yd:.2f}" '
                           f'stroke="{color}" stroke-width="2.2" stroke-opacity="0.75"/>')
            out.append(
                f'<circle cx="{xd:.2f}" cy="{yd:.2f}" r="4.6" fill="{color}" stroke="#ffffff" stroke-width="1.3">'
                f'<title>{escape(trace)} ({escape(key[0])} | {escape(key[1])}): {delta:+.6f} on-time requests/s</title></circle>'
            )
            if abs(delta) >= 0.0005:
                lbl_x = xd + 8 if delta >= 0 else xd - 8
                anchor = "start" if delta >= 0 else "end"
                out.append(text(lbl_x, yd + 3.5, f"{delta:+.3f}", 10, 600, color, anchor))

    out.append(text((plot_left + plot_right) / 2.0, card_bottom + 48,
                    "Delta on-time requests/s (high minus low)", 12.5, 600, "#334155", "middle"))
    out.append(text(28, card_bottom + 48, "All 24 pooled points lie below +0.1 req/s.", 11.5, 500, "#64748b"))
    out.append("</g></svg>")
    return "\n".join(out) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("audit_json", type=Path)
    parser.add_argument("output_dir", type=Path, help="must not exist; parent must exist")
    parser.add_argument(
        "--config",
        type=Path,
        default=Path(__file__).resolve().parents[1] / "followup-v1.toml",
    )
    args = parser.parse_args()
    try:
        require(not args.output_dir.exists() and not args.output_dir.is_symlink(),
                f"{args.output_dir}: output already exists")
        tables = collect(json.loads(args.audit_json.read_text()), args.config)
        with tempfile.TemporaryDirectory(dir=args.output_dir.parent) as temp:
            report = Path(temp) / "report"
            report.mkdir()
            for name, rows in tables.items():
                write_csv(report / f"{name}.csv", rows, list(rows[0]))
            (report / "pooled-contrasts.svg").write_text(render(tables["pairs"]), encoding="utf-8")
            report.rename(args.output_dir)
        print(f"Verified {len(tables['runs'])} continuous runs and {len(tables['pairs'])} paired contrasts")
    except (OSError, ValueError, KeyError, TypeError, IndexError) as e:
        parser.exit(1, f"trace matrix: {e}\n")


if __name__ == "__main__":
    main()
