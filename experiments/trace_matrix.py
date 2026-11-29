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
    pooled = {(r["trace"], r["factors"], r["held_fixed"]): r["delta_goodput_rps"]
              for r in pairs if r["block"] == "pooled"}
    labels = [(r["factors"], r["held_fixed"]) for r in pairs
              if r["trace"] == TRACES[0] and r["block"] == "pooled"]
    lo = min(-.005, min(pooled.values()) - .005)
    hi = max(.105, max(pooled.values()) + .005)

    def x(delta):
        return 390 + 600 * (delta - lo) / (hi - lo)

    def label(x, y, text, size=14, style=""):
        return f'<text x="{x}" y="{y}" font-size="{size}" {style}>{text}</text>'

    out = ['<svg xmlns="http://www.w3.org/2000/svg" width="1020" height="518" viewBox="0 0 1020 518" '
           'role="img" aria-labelledby="title description">',
           '<title id="title">Continuous trace matrix: paired goodput changes</title>',
           '<desc id="description">Twelve high-minus-low contrasts, each holding the remaining two factors fixed. '
           'One dot per trace, matched across 26 cohorts. Dashed line marks the +0.1 useful-gain scale.</desc>',
           '<rect width="1020" height="518" fill="white"/>',
           '<g font-family="sans-serif" fill="#18242e">',
           label(20, 33, 'Continuous trace matrix: paired goodput changes', 22),
           label(20, 59, 'Original replay speed · 26 matched cohorts per trace · qualified A100 subset'),
           label(20, 95, 'Factor ↑  |  other factors held fixed', style='font-weight="bold"')]
    for j, key in enumerate(labels):
        y = 119 + 28 * j
        if key == ("menu", "scheduler-aware / aware"):
            out.append(f'<rect x="12" y="{y-13}" width="987" height="27" fill="#e7f1f9"/>')
        out.append(label(20, y + 5, '  |  '.join(key)))
    for tick in (0, .025, .05, .075, USEFUL_GAIN):
        xx = x(tick)
        color, dash = ('#88411b', ' stroke-dasharray="4 3"') if tick == USEFUL_GAIN else ('#b9c4cc', '')
        out.extend([f'<line x1="{xx}" y1="105" x2="{xx}" y2="443" stroke="{color}"{dash}/>',
                    label(xx, 462, f'{tick:g}', 12, 'text-anchor="middle"')])
    for j, key in enumerate(labels):
        for trace, dy, color in zip(TRACES, (-5, 5), ('#0072b2', '#a44213'), strict=True):
            delta = pooled[trace, *key]
            out.append(f'<circle cx="{x(delta)}" cy="{119+28*j+dy}" r="4" fill="{color}">'
                       f'<title>{trace}: {delta:+.6f} on-time requests/s</title></circle>')
    out.extend([label(20, 490, '● Conversation', style='fill="#0072b2"'),
                label(155, 490, '● Tool/agent', style='fill="#a44213"'),
                label(20, 509, 'Shading: registered primary menu contrast', 12),
                label(690, 490, 'Δ on-time requests/s (high − low)', style='text-anchor="middle"'),
                label(990, 509, 'Dashed: +0.1 useful-gain scale', 12, 'text-anchor="end"'), '</g></svg>'])
    return '\n'.join(out) + '\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("audit_json", type=Path)
    parser.add_argument("output_dir", type=Path, help="must not exist; parent must exist")
    parser.add_argument("--config", type=Path, default=Path(__file__).with_name("followup-v1.toml"))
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
