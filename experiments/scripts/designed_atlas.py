#!/usr/bin/env python3
"""Check designed replay audit data, then publish paired tables and an SVG atlas."""
import argparse
import csv
import hashlib
import itertools
import json
import statistics
import tempfile
from pathlib import Path
from xml.sax.saxutils import escape

SEEDS = {11: (1, 2, 3), 23: (2, 3, 1), 47: (3, 1, 2)}
RATES = (536870912, 1073741824, 2147483648, 13421772800)
TRAFFIC = ("no-injection", "independent", "joinable")
FACTORS = {
    "menu": ("longest", "budgeted"),
    "compute": ("serial", "scheduler-aware"),
    "link": ("nominal", "aware"),
}
B = 64 * (1 << 20)  # Physical bytes per full block.
PROBE = 5_000_000_000
END = 8_000_000_000
SECONDS = (END - PROBE) / 1e9
MEASURED = range(8, 17)
TICKS = [t * 1_000_000 for t in (0, 1000, 2000, 3000, 4000, 4900, 4900,
                               5000, 5000, 5025, 5500, 5500, 5525, 6000, 6000, 6025)]
TOKENS = [1] * 5 + [64, 256] + [96, 64, 32] * 3


def check(ok, message):
    if not ok:
        raise ValueError(message)


def p95(values):
    values = sorted(values)
    return values[(95 * len(values) + 99) // 100 - 1] if values else None


def validate(run, key, ttft_target, tpot_target):
    seed, _, traffic, *policy = key
    order = SEEDS[seed]
    rows = dict(run["ledger"])
    check([i for i, _ in run["ledger"]] == list(range(1, 17)), "wrong ledger IDs/order")
    check([r["arrival_ns"] for r in rows.values()] == TICKS, "wrong offered ticks")
    check([i for i, r in rows.items() if PROBE <= r["arrival_ns"] < END] == list(MEASURED),
          "wrong measured IDs")
    ttft, tpot, on_time = {}, {}, set()
    incomplete = ttft_misses = tpot_misses = 0
    for i, row in rows.items():
        tick, first, last, n = (row[k] for k in ("arrival_ns", "first_ns", "last_ns", "emitted"))
        status = row["status"]
        check(status in ("completed", "rejected", "decode_capacity_failure"), f"status at {i}")
        check((status == "rejected") == (row["placement"] is None), f"placement at {i}")
        check(0 <= n <= TOKENS[i - 1] and (status == "completed") == (n == TOKENS[i - 1]),
              f"output accounting at {i}")
        if n:
            check(tick < first <= last and (n == 1) == (first == last), f"token ticks at {i}")
        else:
            check(first is last is None, f"no-token ticks at {i}")
        if i not in MEASURED:
            continue
        if n:
            ttft[i] = first - tick
        if n > 1:
            tpot[i] = (last - first) / (n - 1)
        miss_ttft = not n or ttft[i] > ttft_target
        miss_tpot = n > 1 and last - first > tpot_target * (n - 1)
        ttft_misses += miss_ttft
        tpot_misses += miss_tpot
        incomplete += status != "completed"
        if status == "completed" and not (miss_ttft or miss_tpot):
            on_time.add(i)

    neighbor = run["neighbor_token_ns"]
    check(len(neighbor) == rows[7]["emitted"] and 0 < sum(t < PROBE for t in neighbor),
          "neighbor token accounting")
    check(neighbor[0] == rows[7]["first_ns"] and neighbor[-1] == rows[7]["last_ns"]
          and all(a < b for a, b in itertools.pairwise(neighbor)), "neighbor token order")
    gaps = [b - a for a, b in itertools.pairwise(neighbor) if b >= PROBE]

    # With ample KV in this frozen workload, all reusable families stay on A;
    # each receipt creates a new resident block on B, not a retransmission.
    setup_family = {"no-injection": None, "independent": 4, "joinable": order[0]}[traffic]
    physical = {}
    previous = PROBE
    for tick, dest, block in run["receipts"]:
        family = block[0] // 100
        cut = len(block)
        check(dest == "B" and 1 <= family <= 4 and 1 <= cut <= 12
              and block == list(range(family * 100 + 1, family * 100 + 1 + cut))
              and previous <= tick and (family, cut) not in physical, "unexpected physical receipt")
        physical[family, cut] = tick
        previous = tick
    setup = {block: tick for block, tick in physical.items() if block[0] == setup_family}
    check(len(setup) == (12 if setup_family else 0) and len(set(setup.values())) <= 1,
          "wrong setup receipts (must be one whole batch)")
    routed = set(physical) - set(setup)
    check(len(setup) * B == run["injected_delivered_bytes"]
          and len(routed) * B == run["routed_delivered_bytes"], "wrong physical byte attribution")

    forecasts, decisions = run["forecasts"], run["decisions"]
    check([f["request_id"] for f in forecasts] == list(MEASURED)
          and [d["request_id"] for d in decisions] == list(MEASURED), "wrong scoring IDs")
    eligible = interiors = 0
    errors = []
    labels = []
    claimed = set()
    for i, f, d in zip(MEASURED, forecasts, decisions, strict=True):
        family = order[(i - 8) // 3]
        cuts = f["feasible_remote_cuts"]
        check(len(cuts) == 2 and not cuts[0] and cuts[1] == sorted(set(cuts[1]))
              and all(1 <= k <= 12 for k in cuts[1]), f"feasible cuts at {i}")
        eligible += len(cuts[1]) > 1
        winner, placed = f["winner"], d["placement"]
        check(placed == rows[i]["placement"] and
              placed == ([winner["worker"], winner["action"]] if winner else None), f"winner at {i}")
        phases, fallback = f["projected_phases"], f["fell_back_to_serial"]
        expected_candidates = 2 + (len(cuts[1]) if policy[0] == "budgeted" else bool(cuts[1]))
        check((f["candidate_count"] == expected_candidates if winner else f["candidate_count"] == 0)
              and 0 <= phases <= 4096 and (not fallback or phases == 4096)
              and (policy[1] != "serial" or phases == 0), f"scoring work at {i}")
        new = d["new_copy_bytes"]
        joins = d["joined_batches"]
        check(bool(joins) == bool(d["joined_remaining_bytes"]), f"join accounting at {i}")
        if winner and i in ttft:
            errors.append(winner["predicted_ttft_ns"] - ttft[i])
        if not winner:
            labels.append("none")
            check(not (new or joins), f"rejected copy at {i}")
            continue
        worker, action = placed
        cut = winner["total_prefix_blocks"]
        kind = action["kind"]
        labels.append(f"{worker}/{cut}{'x' if kind == 'transfer' else 'l'}")
        check(new == winner["new_copy_bytes"], f"forecast byte accounting at {i}")
        if kind != "transfer":
            check(not (new or joins), f"local copy at {i}")
            continue
        check(worker == "B" and cut == action["prefix_blocks"] and cut in cuts[1]
              and (policy[0] == "budgeted" or cut == cuts[1][-1]), f"selected transfer at {i}")
        interiors += cut < cuts[1][-1]
        # Newly sent blocks have not been claimed by either setup or an earlier copy.
        # Some other blocks in the target prefix can have been computed locally.
        pending = {block for block, tick in physical.items() if block[0] == family
                   and block[1] <= cut and tick > TICKS[i - 1]}
        started = pending & (routed - claimed)
        joined = pending & (claimed | set(setup))
        check(len(started) * B == new and bool(joined) == bool(joins), f"receipts for cut at {i}")
        check(i not in ttft or all(physical[block] < rows[i]["first_ns"] for block in pending),
              f"first token before receipt at {i}")
        claimed.update(started)
    check(claimed == routed, "unattributed routed receipts")

    info = dict(offered=len(MEASURED), on_time=len(on_time),
                on_time_ids=" ".join(map(str, sorted(on_time))), goodput_rps=len(on_time) / SECONDS,
                incomplete=incomplete, ttft_misses=ttft_misses, tpot_misses=tpot_misses,
                missing_ttft=len(MEASURED) - len(ttft), p95_ttft_ns=p95(ttft.values()),
                p95_tpot_ns=p95(tpot.values()), median_selected_error_ns=statistics.median(errors) if errors else None,
                probe_cut=labels[0], probe_ttft_ns=ttft.get(8), probe_tpot_ns=tpot.get(8),
                cuts=" ".join(labels), interior_eligible=eligible,
                interior_selected=interiors, join_arrivals=sum(d["joined_batches"] > 0 for d in decisions),
                selected_independent_overlap=sum(d["independent_batches"] > 0 for d in decisions),
                injected_mib=len(setup) * 64, routed_mib=len(routed) * 64,
                candidates=sum(f["candidate_count"] for f in forecasts),
                projected_phases=sum(f["projected_phases"] for f in forecasts),
                fallback_arrivals=sum(f["fell_back_to_serial"] for f in forecasts),
                neighbor_gaps=len(gaps), neighbor_p95_gap_ns=p95(gaps),
                neighbor_max_gap_ns=max(gaps, default=None))
    return info, ttft, on_time


def collect(raw):
    check(raw["measurement_ns"] == {"start": PROBE, "end": END}, "wrong measurement window")
    check((raw["ttft_target_ns"], raw["tpot_target_ns"]) == (10**9, 10**8), "wrong targets")
    expected = set(itertools.product(SEEDS, RATES, TRAFFIC, *FACTORS.values()))
    cases = {}
    digest = raw["runs"][0]["initial_state_sha256"] if raw["runs"] else ""
    for r in raw["runs"]:
        key = (r["seed"], r["link_bytes_per_second"], r["traffic"], *(r["policy"][a] for a in FACTORS))
        check(key in expected and key not in cases, f"unexpected or duplicated cell: {key}")
        try:
            check(len(digest) == 64 and r["initial_state_sha256"] == digest, "different initial state")
            cases[key] = validate(r, key, raw["ttft_target_ns"], raw["tpot_target_ns"])
        except (ValueError, KeyError, TypeError, IndexError) as e:
            raise ValueError(f"{key}: {e}") from e
    check(cases.keys() == expected, f"incomplete matrix: missing {sorted(expected - cases.keys())}")
    return cases


def differences(left, right):
    li, lt, ls = left
    ri, rt, rs = right
    ticks = [rt[i] - lt[i] for i in lt.keys() & rt.keys()]
    gained, lost = rs - ls, ls - rs

    def diff(metric):
        a, b = li[metric], ri[metric]
        return None if a is None or b is None else b - a

    return dict(left_probe_cut=li["probe_cut"], right_probe_cut=ri["probe_cut"],
                gained_ids=" ".join(map(str, sorted(gained))), lost_ids=" ".join(map(str, sorted(lost))),
                gained=len(gained), lost=len(lost), net_on_time=len(gained) - len(lost),
                delta_goodput_rps=(len(gained) - len(lost)) / SECONDS,
                paired_ttfts=len(ticks), missing_either_ttft=len(MEASURED) - len(ticks),
                missing_left_only=len(rt.keys() - lt.keys()), missing_right_only=len(lt.keys() - rt.keys()),
                missing_both=len(MEASURED) - len(lt.keys() | rt.keys()),
                median_paired_ttft_delta_ns=statistics.median(ticks) if ticks else None,
                p95_paired_ttft_delta_ns=p95(ticks), delta_routed_mib=diff("routed_mib"),
                delta_neighbor_p95_gap_ns=diff("neighbor_p95_gap_ns"),
                delta_neighbor_max_gap_ns=diff("neighbor_max_gap_ns"))


def comparisons(cases):
    pairs, ranges, atlas = [], [], {}
    metrics = ("net_on_time", "delta_goodput_rps", "median_paired_ttft_delta_ns",
               "p95_paired_ttft_delta_ns", "missing_either_ttft", "delta_routed_mib",
               "delta_neighbor_p95_gap_ns", "delta_neighbor_max_gap_ns")
    for rate, traffic in itertools.product(RATES, TRAFFIC):
        for axis, factor in enumerate(FACTORS):
            for settings in itertools.product(*[v if k != factor else (None,) for k, v in FACTORS.items()]):
                key = dict(link_bytes_per_second=rate, traffic=traffic, contrast=factor,
                           **dict(zip(FACTORS, settings)))
                base, treatment = list(settings), list(settings)
                base[axis], treatment[axis] = FACTORS[factor]
                group = [differences(cases[seed, rate, traffic, *base], cases[seed, rate, traffic, *treatment])
                         for seed in SEEDS]
                pairs.extend(dict(seed=seed, **key, **d) for seed, d in zip(SEEDS, group, strict=True))
                span = {}
                for m in metrics:
                    values = [d[m] for d in group if d[m] is not None]
                    span[f"{m}_min"] = min(values, default=None)
                    span[f"{m}_max"] = max(values, default=None)
                    span[f"{m}_n_defined"] = len(values)
                ranges.append(dict(**key, **span))
                atlas[rate, traffic, factor, settings] = group
    return pairs, ranges, atlas


def render(atlas):
    panels = [
        ("menu", (None, "scheduler-aware", "aware"),
         "Menu contrast: budgeted minus longest", "held fixed: scheduler-aware / aware"),
        ("compute", ("longest", None, "aware"),
         "Compute forecast: scheduler-aware minus serial", "held fixed: longest / aware"),
        ("link", ("longest", "serial", None),
         "Link forecast: contention-aware minus nominal", "held fixed: longest / serial"),
    ]
    font = "system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif"
    width, height = 1120, 1280
    svg = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
        '<title id="title">Designed workload regime map on the registered A100 model</title>',
        '<desc id="desc">Synthetic A100 designed workload (not Mooncake), 9 offered arrivals per run over a 3 s '
        'measurement window across seeds 11, 23, and 47. Three one-factor contrast panels show probe cuts, paired '
        'goodput, median paired TTFT, max neighbor gap, and physical routed MiB deltas.</desc>',
        f'<rect width="{width}" height="{height}" rx="12" fill="#ffffff"/>',
        f'<rect x="0.75" y="0.75" width="{width - 1.5}" height="{height - 1.5}" rx="11.25" '
        'fill="none" stroke="#dce4ee" stroke-width="1.5"/>',
        f'<g font-family="{font}">',
    ]

    def text(x, y, s, size=12, weight=400, fill="#334155", anchor="start"):
        svg.append(
            f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
            f'fill="{fill}" text-anchor="{anchor}">{escape(s)}</text>'
        )

    def span(group, field, scale=1, digits=0):
        values = [d[field] / scale for d in group if d[field] is not None]
        if not values:
            return "n/a"
        lo, hi = (f"{x:+.{digits}f}" if abs(x) >= .5 * 10**-digits else f"{0:.{digits}f}"
                  for x in (min(values), max(values)))
        result = lo if lo == hi else f"{lo}..{hi}"
        return result if len(values) == len(group) else f"{result} ({len(values)}/3)"

    # Header
    text(28, 38, "Designed workload: observed changes on the registered A100 model", 21, 700, "#0f172a")
    text(28, 60, "Synthetic A100 designed workload (not Mooncake) · 9 offered arrivals/run · 3 s window · seeds 11 / 23 / 47",
         12.5, 500, "#475569")

    # Top legend swatch row
    legend = [
        ("Gain", "#f0fdfa", "#0f766e", "#0f766e"),
        ("Tie", "#f8fafc", "#94a3b8", "#475569"),
        ("Loss", "#fff7ed", "#c2410c", "#c2410c"),
        ("Mixed", "#f5f3ff", "#6d28d9", "#6d28d9"),
    ]
    lx = 28
    text(lx, 93, "Goodput outcome:", 12, 600, "#475569")
    lx += 112
    for name, bg, border, fg in legend:
        w = 64 if name != "Mixed" else 70
        svg.append(f'<rect x="{lx}" y="78" width="{w}" height="22" rx="11" fill="{bg}" stroke="{border}" stroke-width="1.2"/>')
        svg.append(f'<circle cx="{lx + 13}" cy="89" r="4" fill="{border}"/>')
        text(lx + 23, 93, name, 11.5, 600, fg)
        lx += w + 10
    text(1092, 93, "Probe cut: worker/blocks (x = transfer, l = local)", 12, 500, "#64748b", "end")

    # Three panels
    for panel, (factor, settings, title, fixed_note) in enumerate(panels):
        top = 116 + 382 * panel
        svg.append(f'<rect x="24" y="{top}" width="1072" height="366" rx="10" fill="#f8fafc" stroke="#dce4ee" stroke-width="1"/>')
        text(42, top + 28, title, 15.5, 700, "#0f172a")
        pill_w = 248
        svg.append(f'<rect x="{1078 - pill_w}" y="{top + 11}" width="{pill_w}" height="24" rx="12" '
                   'fill="#ffffff" stroke="#dce4ee" stroke-width="1"/>')
        text(1078 - pill_w / 2, top + 27, fixed_note, 11.5, 600, "#475569", "middle")

        for col, rate in enumerate(RATES):
            x = 152 + 234 * col
            text(x + 112, top + 54, f"{rate / (1 << 30):g} GiB/s", 13, 700, "#334155", "middle")
            for row, traffic in enumerate(TRAFFIC):
                y = top + 64 + row * 98
                if col == 0:
                    text(42, y + 42, traffic, 12.5, 700, "#334155")
                    sub = {"no-injection": "idle link", "independent": "competing copy", "joinable": "shared prefix"}[traffic]
                    text(42, y + 58, sub, 11, 400, "#64748b")
                group = atlas[rate, traffic, factor, settings]
                net = [d["net_on_time"] for d in group]
                if min(net) < 0 < max(net):
                    bg, border, accent, gp_col = "#f5f3ff", "#c4b5fd", "#6d28d9", "#6d28d9"
                elif min(net) < 0:
                    bg, border, accent, gp_col = "#fff7ed", "#fdba74", "#c2410c", "#c2410c"
                elif max(net) > 0:
                    bg, border, accent, gp_col = "#f0fdfa", "#99f6e4", "#0f766e", "#0f766e"
                else:
                    bg, border, accent, gp_col = "#ffffff", "#dce4ee", "#94a3b8", "#475569"

                svg.append(f'<rect x="{x}" y="{y}" width="224" height="90" rx="7" fill="{bg}" stroke="{border}" stroke-width="1.1"/>')
                svg.append(f'<rect x="{x}" y="{y}" width="4.5" height="90" rx="2.25" fill="{accent}"/>')
                cuts = list(dict.fromkeys(d["left_probe_cut"] + " → " + d["right_probe_cut"] for d in group))
                cut_changed = any(d["left_probe_cut"] != d["right_probe_cut"] for d in group)
                text(x + 13, y + 18, "Probe: " + ", ".join(cuts), 11.5, 700, accent if cut_changed else "#0f172a")
                svg.append(f'<line x1="{x + 12}" y1="{y + 24}" x2="{x + 214}" y2="{y + 24}" stroke="{border}" stroke-width="0.8"/>')

                rows_data = [
                    ("Goodput Δ", f"{span(group, 'delta_goodput_rps', digits=2)} req/s", gp_col, 700 if min(net) != 0 or max(net) != 0 else 500),
                    ("Med. TTFT Δ", f"{span(group, 'median_paired_ttft_delta_ns', 1e6)} ms", "#334155", 500),
                    ("Max nbr gap Δ", f"{span(group, 'delta_neighbor_max_gap_ns', 1e6)} ms", "#334155", 500),
                    ("Routed Δ", f"{span(group, 'delta_routed_mib')} MiB", "#334155", 500),
                ]
                for idx, (k_lbl, v_lbl, v_col, v_w) in enumerate(rows_data):
                    ry = y + 39 + idx * 15
                    text(x + 13, ry, k_lbl, 11, 500, "#64748b")
                    text(x + 214, ry, v_lbl, 11, v_w, v_col, "end")

    svg.append("</g></svg>")
    return "\n".join(svg) + "\n"


def write_csv(path, rows):
    with path.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw_json", type=Path)
    parser.add_argument("output_dir", type=Path, help="must not exist")
    parser.add_argument(
        "--config",
        type=Path,
        default=Path(__file__).resolve().parents[1] / "followup-v1.toml",
    )
    args = parser.parse_args()
    try:
        raw = json.loads(args.raw_json.read_text())
        check(raw["registration_sha256"] == hashlib.sha256(args.config.read_bytes()).hexdigest(),
              "registration digest mismatch")
        cases = collect(raw)
        pairs, ranges, atlas = comparisons(cases)
        svg = render(atlas)
        runs = [dict(seed=seed, link_bytes_per_second=rate, traffic=traffic, menu=menu,
                     compute=compute, link=link, **info)
                for (seed, rate, traffic, menu, compute, link), (info, _, _) in cases.items()]
        check(not args.output_dir.exists(), f"{args.output_dir}: output directory already exists")
        with tempfile.TemporaryDirectory(dir=args.output_dir.parent) as temp:
            staged = Path(temp) / "report"
            staged.mkdir()
            write_csv(staged / "runs.csv", runs)
            write_csv(staged / "pairs.csv", pairs)
            write_csv(staged / "ranges.csv", ranges)
            (staged / "atlas.svg").write_text(svg, encoding="utf-8")
            staged.rename(args.output_dir)
        print(f"Checked {len(runs)} runs, {len(pairs)} paired comparisons, {len(ranges)} ranges")
    except (OSError, ValueError, KeyError, TypeError, IndexError) as e:
        parser.exit(1, f"designed atlas: {e}\n")


if __name__ == "__main__":
    main()
