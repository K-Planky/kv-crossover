#!/usr/bin/env python3
"""Deterministically render publication-grade SVG figures for kv-crossover from verified audit outputs."""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import sys
import tomllib
from pathlib import Path
from xml.sax.saxutils import escape

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import replication  # noqa: E402
import trace_matrix  # noqa: E402

FONT = "system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif"

# Unified Okabe-Ito-inspired colorblind-safe palette
TEAL = "#0f766e"
TEAL_LIGHT = "#ccfbf1"
TEAL_SOFT = "#f0fdfa"
TEAL_BORDER = "#99f6e4"

SAPPHIRE = "#1d4ed8"
SAPPHIRE_DARK = "#1e3a8a"
SAPPHIRE_LIGHT = "#dbeafe"
SAPPHIRE_SOFT = "#eff6ff"
SAPPHIRE_BORDER = "#93c5fd"

AMBER = "#c2410c"
AMBER_DARK = "#9a3412"
AMBER_LIGHT = "#ffedd5"
AMBER_SOFT = "#fff7ed"
AMBER_BORDER = "#fdba74"

PLUM = "#6d28d9"
PLUM_LIGHT = "#ede9fe"
PLUM_SOFT = "#f5f3ff"
PLUM_BORDER = "#c4b5fd"

INK_TITLE = "#0f172a"
INK_BODY = "#334155"
INK_MUTED = "#64748b"
SLATE = "#475569"
SLATE_LIGHT = "#f1f5f9"
SURFACE = "#f8fafc"
BORDER = "#dce4ee"
GRID = "#e2e8f0"
AXIS = "#94a3b8"


def svg_open(width: int, height: int, title: str, desc: str) -> list[str]:
    return [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">',
        f'<title id="title">{escape(title)}</title>',
        f'<desc id="desc">{escape(desc)}</desc>',
        f'<rect width="{width}" height="{height}" rx="12" fill="#ffffff"/>',
        f'<rect x="0.75" y="0.75" width="{width - 1.5}" height="{height - 1.5}" rx="11.25" '
        f'fill="none" stroke="{BORDER}" stroke-width="1.5"/>',
        f'<g font-family="{FONT}">',
    ]


def svg_close(parts: list[str]) -> str:
    parts.append("</g></svg>")
    return "\n".join(parts) + "\n"


def txt(
    x: float,
    y: float,
    text: str,
    size: float = 12,
    weight: int = 400,
    fill: str = INK_BODY,
    anchor: str = "start",
    extra: str = "",
) -> str:
    ext = f" {extra}" if extra else ""
    return (
        f'<text x="{x:.2f}" y="{y:.2f}" font-size="{size}" font-weight="{weight}" '
        f'fill="{fill}" text-anchor="{anchor}"{ext}>{escape(text)}</text>'
    )


def render_overlap_forced_boundary(audit_cache: Path) -> str:
    raw = json.loads((audit_cache / "overlap-forced.json").read_text(encoding="utf-8"))
    cell = next(
        c for c in raw["cells"]
        if c["busy_prompt_tokens"] == 1536 and c["rate_bytes_per_second"] == 536870912
    )
    a12_ms = None
    b_points: list[tuple[int, float, bool]] = []
    for branch in cell["branches"]:
        p = branch["forced"]
        ttft_ms = branch["focal_ttft_ns"] / 1e6
        if p["worker"] == "A":
            a12_ms = ttft_ms
        else:
            b_points.append((p["prefix_blocks"], ttft_ms, bool(branch["covered_by_busy_end"])))
    b_points.sort(key=lambda item: item[0])
    assert a12_ms is not None and len(b_points) == 13

    best_k = cell["comparison"]["fastest_interior_b_cuts"][0]
    best_ms = cell["comparison"]["interior_ttft_ns"] / 1e6
    gain_b0 = cell["comparison"]["improvement_vs_local_ns"] / 1e6
    gain_b12 = cell["comparison"]["improvement_vs_longest_ns"] / 1e6
    gap_a12 = best_ms - a12_ms
    covered_max_k = max((k for k, _, cov in b_points if cov), default=0)

    width, height = 840, 456
    px0, px1 = 88.0, 796.0
    py0, py1 = 104.0, 368.0
    ymin, ymax = 1100.0, 1850.0

    def sx(k: int) -> float:
        return px0 + (px1 - px0) * (k / 12.0)

    def sy(ms: float) -> float:
        return py1 - (py1 - py0) * ((ms - ymin) / (ymax - ymin))

    desc = (
        f"Forced-cut probe TTFT on B for the 1,536-token setup at 0.5 GiB/s. "
        f"B/{best_k} reaches the minimum on B at {best_ms:,.1f} ms, beating B/0 by {gain_b0:.1f} ms "
        f"and B/12 by {gain_b12:.1f} ms, while local reuse A/12 remains faster at {a12_ms:,.1f} ms."
    )
    out = svg_open(width, height, "Forced-cut boundary: 1,536-token B setup at 0.5 GiB/s", desc)
    out.append(txt(28, 36, "Forced-cut boundary: interior minimum on B still loses to local A/12", 19.5, 700, INK_TITLE))
    out.append(txt(28, 58, "Synthetic A100 forced-cut grid · 1,536-token B setup · 0.5 GiB/s link (not a closed-loop policy result)", 12.5, 500, SLATE))

    # Top legend strip
    ly = 82
    out.append(f'<line x1="28" y1="{ly - 4}" x2="54" y2="{ly - 4}" stroke="{TEAL}" stroke-width="2.6"/>')
    out.append(f'<circle cx="41" cy="{ly - 4}" r="3.6" fill="{TEAL}"/>')
    out.append(txt(62, ly, "Forced B/k transfer curve (0 to 12 blocks)", 11.5, 500, INK_BODY))
    out.append(f'<line x1="316" y1="{ly - 4}" x2="342" y2="{ly - 4}" stroke="{PLUM}" stroke-width="2.2" stroke-dasharray="6 4"/>')
    out.append(txt(350, ly, f"Worker A local reuse (A/12 = {a12_ms:,.1f} ms)", 11.5, 500, PLUM))
    out.append(f'<rect x="606" y="{ly - 12}" width="14" height="12" rx="2" fill="{TEAL_SOFT}" stroke="{TEAL_BORDER}" stroke-width="1"/>')
    out.append(txt(626, ly, f"Covered by B busy end (k = 1..{covered_max_k})", 11.5, 500, SLATE))

    # Plot card backdrop
    out.append(f'<rect x="{px0:.1f}" y="{py0:.1f}" width="{px1 - px0:.1f}" height="{py1 - py0:.1f}" '
               f'rx="6" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')

    # Shaded covered-cut zone (k = 1..covered_max_k)
    if covered_max_k > 0:
        cx0 = sx(1) - 18
        cx1 = sx(covered_max_k) + 18
        out.append(f'<rect x="{cx0:.2f}" y="{py0 + 1:.2f}" width="{cx1 - cx0:.2f}" height="{py1 - py0 - 2:.2f}" '
                   f'fill="{TEAL_LIGHT}" fill-opacity="0.38"/>')
        out.append(txt((cx0 + cx1) / 2.0, sy(1265.0), "Covered", 10.5, 700, TEAL, "middle"))
        out.append(txt((cx0 + cx1) / 2.0, sy(1232.0), f"(k = 1..{covered_max_k})", 9.5, 500, TEAL, "middle"))

    # Horizontal gridlines
    for tick in range(1100, 1851, 100):
        yy = sy(tick)
        out.append(f'<line x1="{px0:.1f}" y1="{yy:.2f}" x2="{px1:.1f}" y2="{yy:.2f}" stroke="{GRID}" stroke-width="1"/>')
        out.append(txt(px0 - 10, yy + 4, f"{tick:,}", 11.5, 500, INK_MUTED, "end"))

    # Vertical ticks for k = 0..12
    for k in range(13):
        xx = sx(k)
        out.append(f'<line x1="{xx:.2f}" y1="{py1:.1f}" x2="{xx:.2f}" y2="{py1 + 6:.1f}" stroke="{AXIS}" stroke-width="1"/>')
        out.append(txt(xx, py1 + 22, str(k), 11.5, 700 if k in (0, best_k, 12) else 500,
                       TEAL if k == best_k else INK_MUTED, "middle"))

    # A/12 horizontal dashed reference line
    ya = sy(a12_ms)
    out.append(f'<line x1="{px0:.1f}" y1="{ya:.2f}" x2="{px1:.1f}" y2="{ya:.2f}" '
               f'stroke="{PLUM}" stroke-width="2.2" stroke-dasharray="7 5"/>')
    out.append(f'<rect x="{px1 - 196:.1f}" y="{ya - 26:.2f}" width="188" height="22" rx="11" '
               f'fill="{PLUM_SOFT}" stroke="{PLUM_BORDER}" stroke-width="1"/>')
    out.append(txt(px1 - 102, ya - 11.5, f"Local A/12: {a12_ms:,.1f} ms (0 MiB)", 11, 700, PLUM, "middle"))

    # Polyline for B/0..B/12
    pts = " ".join(f"{sx(k):.2f},{sy(ms):.2f}" for k, ms, _ in b_points)
    out.append(f'<polyline points="{pts}" fill="none" stroke="{TEAL}" stroke-width="2.6" stroke-linejoin="round"/>')

    # Points
    for k, ms, _ in b_points:
        xx, yy = sx(k), sy(ms)
        if k == best_k:
            out.append(f'<circle cx="{xx:.2f}" cy="{yy:.2f}" r="11" fill="{TEAL_LIGHT}" stroke="{TEAL}" stroke-width="1.2" stroke-opacity="0.7"/>')
            out.append(
                f'<circle cx="{xx:.2f}" cy="{yy:.2f}" r="5.5" fill="{TEAL}" stroke="#ffffff" stroke-width="1.8">'
                f'<title>B/{k}: {ms:,.3f} ms (best on B)</title></circle>'
            )
        else:
            out.append(
                f'<circle cx="{xx:.2f}" cy="{yy:.2f}" r="3.8" fill="{TEAL}" stroke="#ffffff" stroke-width="1.3">'
                f'<title>B/{k}: {ms:,.3f} ms</title></circle>'
            )

    # Endpoint value labels
    b0_ms = b_points[0][1]
    b12_ms = b_points[-1][1]
    out.append(txt(sx(0) + 8, sy(b0_ms) - 10, f"B/0: {b0_ms:,.1f} ms", 11, 600, INK_BODY))
    out.append(txt(sx(12) - 8, sy(b12_ms) - 12, f"B/12: {b12_ms:,.1f} ms", 11, 600, INK_BODY, "end"))

    # Callout box for B/3 interior minimum in the open region below curve and above A/12
    bx, by = sx(best_k), sy(best_ms)
    box_x, box_y, box_w, box_h = 314.0, 240.0, 376.0, 68.0
    out.append(f'<path d="M{bx:.2f} {by + 11:.2f} L{bx + 18:.2f} {box_y + 20:.2f} H{box_x:.2f}" '
               f'fill="none" stroke="{TEAL}" stroke-width="1.4" stroke-dasharray="3 2"/>')
    out.append(f'<rect x="{box_x:.1f}" y="{box_y:.1f}" width="{box_w:.1f}" height="{box_h:.1f}" rx="8" '
               f'fill="#ffffff" stroke="{TEAL_BORDER}" stroke-width="1.3"/>')
    out.append(f'<rect x="{box_x:.1f}" y="{box_y:.1f}" width="4.5" height="{box_h:.1f}" rx="2.25" fill="{TEAL}"/>')
    out.append(txt(box_x + 14, box_y + 19, f"Best on B: B/{best_k} = {best_ms:,.1f} ms ({best_k * 64} MiB)", 12, 700, TEAL))
    out.append(txt(box_x + 14, box_y + 38, f"Beats B/0 by {gain_b0:.1f} ms and B/12 by {gain_b12:.1f} ms", 11.5, 500, INK_BODY))
    out.append(txt(box_x + 14, box_y + 56, f"Local A/12 is still {gap_a12:.1f} ms faster ({a12_ms:,.1f} ms)", 11.5, 600, PLUM))

    # Axis titles
    out.append(txt((px0 + px1) / 2.0, 414, "Blocks copied to Worker B (forced cut k, 64 MiB/block)", 12.5, 600, INK_BODY, "middle"))
    out.append(txt(26, (py0 + py1) / 2.0, "Probe TTFT (ms)", 12.5, 600, INK_BODY, "middle",
                   f'transform="rotate(-90 26 {(py0 + py1) / 2.0:.1f})"'))
    out.append(txt(28, 439, "Marker B/3 achieves the fastest forced placement on B despite arriving 52.1 ms after B's zero-copy busy end.",
                   11, 400, INK_MUTED))

    return svg_close(out)


def render_overlap_source_forced_boundary(audit_cache: Path) -> str:
    raw = json.loads((audit_cache / "overlap-source-forced.json").read_text(encoding="utf-8"))
    level_order = ["original", "two_fifths", "four_fifths"]
    level_busy_ms: dict[str, float] = {}
    series_data: dict[tuple[int, float], dict[str, tuple[int, float, bool]]] = {}

    for cell in raw["cells"]:
        replay = cell["replay"]
        if not replay["comparison"]["practical_win"]:
            continue
        lvl = cell["source_level"]
        busy_ms = (cell["source_busy_end_ns"] - 5_000_000_000) / 1e6
        level_busy_ms[lvl] = busy_ms
        tokens = replay["busy_prompt_tokens"]
        rate_gib = replay["rate_bytes_per_second"] / (1 << 30)
        cut = replay["comparison"]["fastest_interior_b_cuts"][0]
        imp_ms = cell["comparison_and_outcomes"]["improvement_vs_a12_ns"] / 1e6
        is_global = bool(cell["comparison_and_outcomes"]["practical_global_interior_win"])
        series_data.setdefault((tokens, rate_gib), {})[lvl] = (cut, imp_ms, is_global)

    width, height = 996, 514
    xmin = level_busy_ms["original"]
    xmax = level_busy_ms["four_fifths"]
    ymin, ymax = -660.0, 700.0

    desc = (
        "Two-panel forced-cut chart comparing the four B-only practical interior cuts against local A/12 "
        "across three measured A setup busy-end levels (original, two_fifths, four_fifths). "
        "Three cases meet the >= +20 ms practical threshold at two_fifths and all four meet it at four_fifths. "
        "Lines connect measured setup levels only and do not represent intermediate simulations."
    )
    out = svg_open(width, height, "Source-queue crossover: best B interior cut vs A/12", desc)
    out.append(txt(38, 36, "Source-queue crossover: TTFT saved by best B interior cut vs A/12", 19.5, 700, INK_TITLE))
    out.append(txt(38, 58, "Synthetic A100 forced-cut source-queue grid · 4 B-only practical cases · lines connect measured setup levels (not intermediate simulations)", 12, 500, SLATE))

    panels = [
        (1536, "B setup: 1,536 tokens", 38.0, [
            (0.375, SAPPHIRE, "circle", 10.0),
            (0.5, AMBER, "square", -8.0),
        ]),
        (4096, "B setup: 4,096 tokens", 514.0, [
            (0.375, PLUM, "diamond", 0.0),
            (0.5, TEAL, "triangle", 0.0),
        ]),
    ]

    def marker(shape: str, cx: float, cy: float, color: str, tip: str = "") -> str:
        title_el = f"<title>{escape(tip)}</title>" if tip else ""
        if shape == "circle":
            return f'<circle cx="{cx:.2f}" cy="{cy:.2f}" r="5" fill="{color}" stroke="#ffffff" stroke-width="1.5">{title_el}</circle>'
        if shape == "square":
            return (f'<rect x="{cx - 4.5:.2f}" y="{cy - 4.5:.2f}" width="9" height="9" rx="1.5" '
                    f'fill="{color}" stroke="#ffffff" stroke-width="1.5">{title_el}</rect>')
        if shape == "diamond":
            pts = f"{cx:.2f},{cy - 6:.2f} {cx + 6:.2f},{cy:.2f} {cx:.2f},{cy + 6:.2f} {cx - 6:.2f},{cy:.2f}"
            return f'<polygon points="{pts}" fill="{color}" stroke="#ffffff" stroke-width="1.4">{title_el}</polygon>'
        pts = f"{cx:.2f},{cy - 5.8:.2f} {cx + 5.8:.2f},{cy + 4.8:.2f} {cx - 5.8:.2f},{cy + 4.8:.2f}"
        return f'<polygon points="{pts}" fill="{color}" stroke="#ffffff" stroke-width="1.4">{title_el}</polygon>'

    card_y, card_h, card_w = 78.0, 360.0, 454.0
    for tokens, panel_title, card_x, specs in panels:
        out.append(f'<rect x="{card_x:.1f}" y="{card_y:.1f}" width="{card_w:.1f}" height="{card_h:.1f}" '
                   f'rx="10" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
        out.append(txt(card_x + 18, card_y + 26, panel_title, 14.5, 700, INK_TITLE))

        px0, px1 = card_x + 68.0, card_x + 318.0
        py0, py1 = card_y + 44.0, card_y + 296.0

        def sx(ms: float) -> float:
            return px0 + (px1 - px0) * ((ms - xmin) / (xmax - xmin))

        def sy(val: float) -> float:
            return py1 - (py1 - py0) * ((val - ymin) / (ymax - ymin))

        # Inner white plot box
        out.append(f'<rect x="{px0:.1f}" y="{py0:.1f}" width="{px1 - px0:.1f}" height="{py1 - py0:.1f}" '
                   f'fill="#ffffff" stroke="{BORDER}" stroke-width="1"/>')

        # Shaded practical region (>= +20 ms)
        y20 = sy(20.0)
        out.append(f'<rect x="{px0 + 1:.1f}" y="{py0 + 1:.1f}" width="{px1 - px0 - 2:.1f}" height="{y20 - py0 - 1:.2f}" '
                   f'fill="{TEAL_LIGHT}" fill-opacity="0.34"/>')
        out.append(txt(px0 + 8, py0 + 16, "Practical win (>= +20 ms)", 10.5, 600, TEAL))

        # Horizontal gridlines
        for tick in range(-600, 601, 200):
            yy = sy(tick)
            stroke = AXIS if tick == 0 else GRID
            sw = 1.4 if tick == 0 else 1.0
            out.append(f'<line x1="{px0:.1f}" y1="{yy:.2f}" x2="{px1:.1f}" y2="{yy:.2f}" stroke="{stroke}" stroke-width="{sw}"/>')
            lbl = f"+{tick}" if tick > 0 else ("0" if tick == 0 else f"−{abs(tick)}")
            out.append(txt(px0 - 8, yy + 3.8, lbl, 11, 600 if tick == 0 else 500, INK_BODY if tick == 0 else INK_MUTED, "end"))

        # +20 ms dashed line
        out.append(f'<line x1="{px0:.1f}" y1="{y20:.2f}" x2="{px1 + 6:.1f}" y2="{y20:.2f}" '
                   f'stroke="{TEAL}" stroke-width="1.5" stroke-dasharray="5 3"/>')
        out.append(txt(px1 + 10, y20 + 3.5, "+20 ms", 10.5, 700, TEAL))

        # Vertical guides and two-line x-axis ticks
        for lvl in level_order:
            xx = sx(level_busy_ms[lvl])
            out.append(f'<line x1="{xx:.2f}" y1="{py0:.1f}" x2="{xx:.2f}" y2="{py1:.1f}" stroke="{GRID}" stroke-width="1"/>')
            out.append(txt(xx, py1 + 18, f"{level_busy_ms[lvl]:,.1f}", 11, 600, INK_BODY, "middle"))
            out.append(txt(xx, py1 + 34, lvl, 10.5, 500, INK_MUTED, "middle"))

        # Series lines, markers, and direct end-of-line labels
        for rate_gib, color, shape, end_dy in specs:
            pts_list = []
            cut_num = None
            last_val = None
            for lvl in level_order:
                cut_num, val, _ = series_data[tokens, rate_gib][lvl]
                pts_list.append((sx(level_busy_ms[lvl]), sy(val), lvl, val))
                last_val = val
            poly = " ".join(f"{x:.2f},{y:.2f}" for x, y, _, _ in pts_list)
            out.append(f'<polyline points="{poly}" fill="none" stroke="{color}" stroke-width="2.5"/>')
            for x, y, lvl, val in pts_list:
                tip = f"{tokens} tok / {rate_gib:g} GiB/s -> B/{cut_num}, {lvl}: {val:+.1f} ms vs A/12"
                out.append(marker(shape, x, y, color, tip))
            # Direct end-of-line label to right of plot
            ex, ey = pts_list[-1][0], pts_list[-1][1]
            ly_end = ey + end_dy
            if abs(end_dy) > 1:
                out.append(f'<line x1="{ex + 6:.2f}" y1="{ey:.2f}" x2="{ex + 16:.2f}" y2="{ly_end:.2f}" '
                           f'stroke="{color}" stroke-width="1" stroke-opacity="0.65"/>')
            out.append(txt(ex + 20, ly_end + 3.5, f"{rate_gib:g} → B/{cut_num}", 11.5, 700, color))
            out.append(txt(ex + 20, ly_end + 17.5, f"({last_val:+.0f} ms)", 10.5, 500, SLATE))

    # Shared axis labels and compact legend strip
    out.append(txt(21, card_y + 170, "TTFT saved vs A/12 (ms)", 12, 600, INK_BODY, "middle",
                   f'transform="rotate(-90 21 {card_y + 170:.1f})"'))
    out.append(txt(width / 2.0 + 6, 462, "A setup busy end after probe arrival (ms)", 12.5, 600, INK_BODY, "middle"))

    # Bottom legend bar
    leg_items = [
        (1536, 0.375, SAPPHIRE, "circle", "1,536 · 0.375 GiB/s → B/2"),
        (1536, 0.5, AMBER, "square", "1,536 · 0.5 GiB/s → B/3"),
        (4096, 0.375, PLUM, "diamond", "4,096 · 0.375 GiB/s → B/5"),
        (4096, 0.5, TEAL, "triangle", "4,096 · 0.5 GiB/s → B/7"),
    ]
    lx = 62.0
    ly = 492.0
    for _, _, col, shp, lbl in leg_items:
        out.append(marker(shp, lx, ly - 4, col))
        out.append(txt(lx + 12, ly, lbl, 11.5, 600, INK_BODY))
        lx += 224.0

    return svg_close(out)


def render_overlap_source_paired_tradeoffs(audit_cache: Path) -> str:
    raw = json.loads((audit_cache / "overlap-source-paired.json").read_text(encoding="utf-8"))
    orig_busy_end = next(c["source_busy_end_ns"] for c in raw["cells"] if c["source_level"] == "original")
    level_rank = {"two_fifths": 0, "four_fifths": 1}

    changed_rows = []
    for cell in raw["cells"]:
        replay = cell["replay"]
        if replay["probe_ttft_change_ns"] == 0:
            continue
        pid = cell["probe_id"]

        def probe_cut(arm: dict) -> str:
            dec = next(d for d in arm["run"]["decisions"] if d["id"] == pid)
            p = dec["placement"]
            return f"{p['worker']}/{p['prefix_blocks']}"

        w = replay["witness"]
        b_row = replay["budgeted"]["run"]["ledger"]["rows"][str(pid)]
        b_ttft_ms = (b_row["first_ns"] - b_row["arrival_ns"]) / 1e6
        changed_rows.append({
            "level": cell["source_level"],
            "added_wait_ms": (cell["source_busy_end_ns"] - orig_busy_end) / 1e6,
            "tokens": w["busy_prompt_tokens"],
            "rate_gib": w["rate_bytes_per_second"] / (1 << 30),
            "longest_cut": probe_cut(replay["longest"]),
            "budgeted_cut": probe_cut(replay["budgeted"]),
            "ttft_saved_ms": -replay["probe_ttft_change_ns"] / 1e6,
            "drain_saved_mib": -replay["drain_received_bytes_change"] / (1 << 20),
            "budgeted_ttft_ms": b_ttft_ms,
        })
    changed_rows.sort(key=lambda r: (level_rank[r["level"]], r["tokens"], r["rate_gib"]))
    assert len(changed_rows) == 7

    ps = raw["primary_slice"]["metrics"]
    mean_ttft_ms = ps["mean_probe_ttft_change_ns"] / 1e6
    mean_drain_mib = (ps["drain_received_bytes_change"] / ps["cells"]) / (1 << 20)
    extra_on_time = ps["on_time_gains"] - ps["on_time_losses"]
    over_target = sum(1 for r in changed_rows if r["budgeted_ttft_ms"] > 1000.0)

    width, height = 1000, 502
    desc = (
        f"Two-column diverging bar chart for the {len(changed_rows)} changed paired-policy cells on the source-queue grid. "
        f"Every changed cell saves 95.5 to 317.7 ms of focal TTFT; five save 192 to 448 MiB of drain traffic, "
        f"one ties at 0 MiB, and one spends 128 MiB more. Primary 18-cell slice averages {mean_ttft_ms:.1f} ms TTFT "
        f"and {mean_drain_mib:.1f} MiB/cell with {extra_on_time} extra on-time probes."
    )
    out = svg_open(width, height, "Paired-policy crossover: focal TTFT saved vs drain traffic saved", desc)
    out.append(txt(28, 36, "Paired-policy crossover: focal TTFT saved vs drain traffic saved", 19.5, 700, INK_TITLE))
    out.append(txt(28, 58, "Synthetic A100 paired-policy source-queue grid · 7 changed probe cells of 54 (47 tie) · positive bars favor budgeted menu", 12, 500, SLATE))

    # Main table/chart card
    card_x, card_y, card_w, card_h = 24.0, 78.0, 952.0, 354.0
    out.append(f'<rect x="{card_x:.1f}" y="{card_y:.1f}" width="{card_w:.1f}" height="{card_h:.1f}" '
               f'rx="10" fill="#ffffff" stroke="{BORDER}" stroke-width="1"/>')
    out.append(f'<path d="M34 {card_y:.1f} H966 Q976 {card_y:.1f} 976 {card_y + 10:.1f} V{card_y + 34:.1f} H24 '
               f'V{card_y + 10:.1f} Q24 {card_y:.1f} 34 {card_y:.1f} Z" fill="{SURFACE}"/>')
    out.append(f'<line x1="24" y1="{card_y + 34:.1f}" x2="976" y2="{card_y + 34:.1f}" stroke="{BORDER}" stroke-width="1"/>')

    # Column geometry
    ttft_x0, ttft_x1 = 342.0, 586.0
    ttft_max = 350.0
    mib_x0, mib_x1 = 636.0, 944.0
    mib_min, mib_max = -180.0, 520.0

    def sx_ttft(ms: float) -> float:
        return ttft_x0 + (ttft_x1 - ttft_x0) * (ms / ttft_max)

    def sx_mib(mib: float) -> float:
        return mib_x0 + (mib_x1 - mib_x0) * ((mib - mib_min) / (mib_max - mib_min))

    out.append(txt(38, card_y + 22, "B setup · link", 12, 700, INK_BODY))
    out.append(txt(214, card_y + 22, "Cut transition", 12, 700, INK_BODY))
    out.append(txt((ttft_x0 + ttft_x1) / 2.0, card_y + 22, "Focal TTFT saved (ms)", 12, 700, INK_BODY, "middle"))
    out.append(txt((mib_x0 + mib_x1) / 2.0, card_y + 22, "Drain traffic saved (MiB)", 12, 700, INK_BODY, "middle"))

    grid_top = card_y + 34.0
    grid_bottom = card_y + card_h - 32.0

    # Gridlines for TTFT
    for tick in (0, 100, 200, 300):
        xx = sx_ttft(tick)
        out.append(f'<line x1="{xx:.2f}" y1="{grid_top:.1f}" x2="{xx:.2f}" y2="{grid_bottom:.1f}" '
                   f'stroke="{AXIS if tick == 0 else GRID}" stroke-width="{1.4 if tick == 0 else 1}"/>')
        out.append(txt(xx, grid_bottom + 18, str(tick), 11, 600 if tick == 0 else 500, INK_MUTED, "middle"))

    # Gridlines for MiB
    for tick in (-128, 0, 128, 256, 384, 512):
        xx = sx_mib(tick)
        out.append(f'<line x1="{xx:.2f}" y1="{grid_top:.1f}" x2="{xx:.2f}" y2="{grid_bottom:.1f}" '
                   f'stroke="{AXIS if tick == 0 else GRID}" stroke-width="{1.4 if tick == 0 else 1}"/>')
        lbl = f"+{tick}" if tick > 0 else ("0" if tick == 0 else f"−{abs(tick)}")
        out.append(txt(xx, grid_bottom + 18, lbl, 11, 600 if tick == 0 else 500, INK_MUTED, "middle"))

    # Render two groups
    y_cursor = grid_top
    groups = [
        ("two_fifths", "Added A wait: +461 ms (two_fifths)", [r for r in changed_rows if r["level"] == "two_fifths"]),
        ("four_fifths", "Added A wait: +921 ms (four_fifths)", [r for r in changed_rows if r["level"] == "four_fifths"]),
    ]
    mib_zero = sx_mib(0.0)
    for g_idx, (_, g_title, rows) in enumerate(groups):
        if g_idx > 0:
            y_cursor += 8.0
        out.append(f'<rect x="25" y="{y_cursor:.1f}" width="950" height="24" fill="{SURFACE}"/>')
        out.append(txt(38, y_cursor + 16, g_title, 11.5, 700, SAPPHIRE_DARK if g_idx == 1 else TEAL))
        y_cursor += 28.0

        for r in rows:
            cy = y_cursor + 15.0
            cell_lbl = f"{r['tokens']:,} tok · {r['rate_gib']:g} GiB/s"
            out.append(txt(38, cy + 4, cell_lbl, 12, 600, INK_BODY))

            # Cut transition badge
            trans = f"{r['longest_cut']} → {r['budgeted_cut']}"
            pill_bg = AMBER_SOFT if r["drain_saved_mib"] < 0 else (SLATE_LIGHT if r["drain_saved_mib"] == 0 else TEAL_SOFT)
            pill_bd = AMBER_BORDER if r["drain_saved_mib"] < 0 else (BORDER if r["drain_saved_mib"] == 0 else TEAL_BORDER)
            pill_fg = AMBER if r["drain_saved_mib"] < 0 else (SLATE if r["drain_saved_mib"] == 0 else TEAL)
            out.append(f'<rect x="212" y="{cy - 10:.1f}" width="98" height="21" rx="10.5" '
                       f'fill="{pill_bg}" stroke="{pill_bd}" stroke-width="1"/>')
            out.append(txt(261, cy + 4, trans, 11, 700, pill_fg, "middle"))

            # Left bar: Focal TTFT saved
            bw = sx_ttft(r["ttft_saved_ms"]) - ttft_x0
            out.append(f'<rect x="{ttft_x0:.2f}" y="{cy - 9:.1f}" width="{bw:.2f}" height="18" rx="4" fill="{TEAL}"/>')
            out.append(txt(ttft_x0 + bw + 7, cy + 4, f"+{r['ttft_saved_ms']:.1f}", 11.5, 700, TEAL))

            # Right bar: Drain traffic saved (diverging)
            mib = r["drain_saved_mib"]
            if mib > 0:
                mw = sx_mib(mib) - mib_zero
                out.append(f'<rect x="{mib_zero:.2f}" y="{cy - 9:.1f}" width="{mw:.2f}" height="18" rx="4" fill="{TEAL}"/>')
                out.append(txt(mib_zero + mw + 7, cy + 4, f"+{mib:.0f}", 11.5, 700, TEAL))
            elif mib < 0:
                x_left = sx_mib(mib)
                mw = mib_zero - x_left
                out.append(f'<rect x="{x_left:.2f}" y="{cy - 9:.1f}" width="{mw:.2f}" height="18" rx="4" fill="{AMBER}"/>')
                out.append(txt(x_left - 6, cy + 4, f"−{abs(mib):.0f}", 11.5, 700, AMBER, "end"))
            else:
                out.append(f'<circle cx="{mib_zero:.2f}" cy="{cy:.1f}" r="4.2" fill="{SLATE}"/>')
                out.append(txt(mib_zero + 9, cy + 4, "0 (tie)", 11.5, 600, INK_MUTED))

            y_cursor += 32.0

    # Footer summary banner
    fy = 444.0
    out.append(f'<rect x="24" y="{fy:.1f}" width="952" height="40" rx="8" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(f'<rect x="24" y="{fy:.1f}" width="4.5" height="40" rx="2.25" fill="{TEAL}"/>')
    summary_line = (
        f"Primary 18-cell slice: {mean_ttft_ms:+.1f} ms mean TTFT, {mean_drain_mib:+.1f} MiB/cell; "
        f"{extra_on_time} extra on-time probes (all {over_target} > 1,000 ms)"
    )
    out.append(txt(40, fy + 24.5, summary_line, 12.5, 600, INK_TITLE))

    return svg_close(out)


def render_kv_routing_overview() -> str:
    width, height = 980, 540
    desc = (
        "Conceptual architecture diagram of KV-prefix routing across two workers connected by a shared KV link. "
        "An incoming prompt with 12 shared 512-token prefix blocks (768 MiB) and an uncached tail arrives at the "
        "router, which chooses between waiting on warm Worker A, recomputing cold on Worker B, or copying k blocks "
        "from A to B in parallel with B's busy phase."
    )
    out = svg_open(width, height, "KV-prefix routing architecture overview", desc)

    # Arrowhead definitions
    out.extend([
        "<defs>",
        f'<marker id="arr-slate" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">'
        f'<path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{SLATE}"/></marker>',
        f'<marker id="arr-sapphire" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">'
        f'<path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{SAPPHIRE}"/></marker>',
        f'<marker id="arr-amber" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">'
        f'<path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{AMBER}"/></marker>',
        f'<marker id="arr-teal" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">'
        f'<path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{TEAL}"/></marker>',
        "</defs>",
    ])

    out.append(txt(28, 36, "KV-prefix routing: compute queues, prefix locality, and shared link contention", 19.5, 700, INK_TITLE))
    out.append(txt(28, 57, "Conceptual architecture diagram (not an audited replay trace) · two identical A100 workers sharing one KV link", 12, 500, SLATE))

    # Top topology canvas
    out.append(f'<rect x="24" y="72" width="932" height="240" rx="10" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')

    # 1. Incoming Prompt Card (left)
    out.append(f'<rect x="42" y="106" width="212" height="170" rx="9" fill="#ffffff" stroke="{BORDER}" stroke-width="1.2"/>')
    out.append(f'<rect x="42" y="106" width="212" height="28" rx="9" fill="{SLATE_LIGHT}"/>')
    out.append(f'<rect x="42" y="124" width="212" height="10" fill="{SLATE_LIGHT}"/>')
    out.append(txt(56, 125, "Incoming Request", 12.5, 700, INK_TITLE))

    out.append(txt(56, 152, "12 shared prefix blocks", 11.5, 700, PLUM))
    out.append(txt(56, 167, "12 x 512 tokens = 768 MiB", 11, 500, INK_MUTED))
    # 12 mini prefix blocks (2 rows of 6)
    for idx in range(12):
        bx = 56 + (idx % 6) * 28
        by = 176 + (idx // 6) * 20
        out.append(f'<rect x="{bx}" y="{by}" width="24" height="15" rx="3" fill="{PLUM_LIGHT}" stroke="{PLUM}" stroke-width="0.9"/>')
        out.append(txt(bx + 12, by + 11, str(idx + 1), 9, 700, PLUM, "middle"))
    out.append(txt(56, 232, "Uncached prompt tail", 11.5, 600, INK_BODY))
    out.append(f'<rect x="56" y="240" width="180" height="18" rx="4" fill="{SLATE_LIGHT}" stroke="{AXIS}" stroke-width="1"/>')
    out.append(txt(146, 253, "new suffix tokens (must prefill)", 10, 500, SLATE, "middle"))

    # Arrow: Request -> Router
    out.append(f'<line x1="254" y1="190" x2="294" y2="190" stroke="{SLATE}" stroke-width="2" marker-end="url(#arr-slate)"/>')

    # 2. KV-Prefix Router Card (center)
    out.append(f'<rect x="298" y="114" width="184" height="154" rx="10" fill="{SAPPHIRE_SOFT}" stroke="{SAPPHIRE}" stroke-width="1.8"/>')
    out.append(txt(390, 140, "KV-Prefix Router", 14, 700, SAPPHIRE_DARK, "middle"))
    out.append(f'<line x1="314" y1="150" x2="466" y2="150" stroke="{SAPPHIRE_BORDER}" stroke-width="1"/>')
    out.append(txt(314, 171, "Scores candidate cuts:", 11.5, 700, INK_TITLE))
    out.append(txt(314, 191, "• Compute queue forecast", 11, 500, INK_BODY))
    out.append(txt(314, 209, "• Shared link forecast", 11, 500, INK_BODY))
    out.append(txt(314, 227, "• Picks min predicted TTFT", 11, 500, INK_BODY))
    out.append(f'<rect x="312" y="238" width="156" height="20" rx="10" fill="#ffffff" stroke="{SAPPHIRE_BORDER}" stroke-width="1"/>')
    out.append(txt(390, 251.5, "No future / output peek", 10, 600, SAPPHIRE, "middle"))

    # Routing arrows from Router to Worker A and Worker B
    # Path 1 -> Worker A
    out.append(f'<path d="M482 152 C510 152, 510 128, 542 128" fill="none" stroke="{SAPPHIRE}" stroke-width="2.2" marker-end="url(#arr-sapphire)"/>')
    out.append(f'<circle cx="512" cy="134" r="10" fill="{SAPPHIRE}"/>')
    out.append(txt(512, 138, "1", 10.5, 700, "#ffffff", "middle"))

    # Path 2 -> Worker B (recompute)
    out.append(f'<path d="M482 222 C510 222, 510 242, 542 242" fill="none" stroke="{AMBER}" stroke-width="2.2" marker-end="url(#arr-amber)"/>')
    out.append(f'<circle cx="512" cy="238" r="10" fill="{AMBER}"/>')
    out.append(txt(512, 242, "2", 10.5, 700, "#ffffff", "middle"))

    # Path 3 -> Worker B (transfer A -> B)
    out.append(f'<path d="M482 244 C512 244, 512 272, 542 272" fill="none" stroke="{TEAL}" stroke-width="2.2" marker-end="url(#arr-teal)"/>')
    out.append(f'<circle cx="512" cy="268" r="10" fill="{TEAL}"/>')
    out.append(txt(512, 272, "3", 10.5, 700, "#ffffff", "middle"))

    # 3. Worker A Card (top right)
    out.append(f'<rect x="546" y="86" width="390" height="86" rx="9" fill="#ffffff" stroke="{PLUM_BORDER}" stroke-width="1.3"/>')
    out.append(f'<rect x="546" y="86" width="5" height="86" rx="2.5" fill="{PLUM}"/>')
    out.append(txt(562, 107, "Worker A", 13.5, 700, INK_TITLE))
    out.append(f'<rect x="634" y="94" width="128" height="18" rx="9" fill="{PLUM_SOFT}" stroke="{PLUM_BORDER}" stroke-width="1"/>')
    out.append(txt(698, 106.5, "Warm prefix holder", 10, 700, PLUM, "middle"))
    # Cached blocks visual
    out.append(txt(562, 128, "KV cache: 12 resident blocks", 11, 600, PLUM))
    for idx in range(12):
        out.append(f'<rect x="{562 + idx * 14}" y="136" width="11.5" height="22" rx="2" fill="{PLUM_LIGHT}" stroke="{PLUM}" stroke-width="0.9"/>')
    # Queue visual on Worker A
    out.append(txt(754, 128, "Compute queue: busy backlog", 11, 600, SAPPHIRE_DARK))
    out.append(f'<rect x="754" y="136" width="166" height="22" rx="4" fill="{SAPPHIRE_LIGHT}" stroke="{SAPPHIRE}" stroke-width="1"/>')
    for sep in (796, 838, 880):
        out.append(f'<line x1="{sep}" y1="137" x2="{sep}" y2="157" stroke="{SAPPHIRE}" stroke-width="0.8" stroke-dasharray="2 2" stroke-opacity="0.32"/>')
    out.append(txt(837, 151, "queued prefills / decodes", 10, 600, SAPPHIRE_DARK, "middle"))

    # Shared Bidirectional KV Link between Worker A and Worker B
    out.append(f'<line x1="630" y1="174" x2="630" y2="210" stroke="{TEAL}" stroke-width="2.4" marker-start="url(#arr-teal)" marker-end="url(#arr-teal)"/>')
    out.append(f'<rect x="650" y="180" width="286" height="24" rx="12" fill="{TEAL_SOFT}" stroke="{TEAL_BORDER}" stroke-width="1"/>')
    out.append(txt(793, 196, "Shared KV link (competing copies share BW)", 10.5, 600, TEAL, "middle"))

    # 4. Worker B Card (bottom right)
    out.append(f'<rect x="546" y="214" width="390" height="84" rx="9" fill="#ffffff" stroke="{TEAL_BORDER}" stroke-width="1.3"/>')
    out.append(f'<rect x="546" y="214" width="5" height="84" rx="2.5" fill="{TEAL}"/>')
    out.append(txt(562, 235, "Worker B", 13.5, 700, INK_TITLE))
    out.append(f'<rect x="634" y="222" width="136" height="18" rx="9" fill="{TEAL_SOFT}" stroke="{TEAL_BORDER}" stroke-width="1"/>')
    out.append(txt(702, 234.5, "Cold / lighter queue", 10, 700, TEAL, "middle"))
    out.append(txt(562, 256, "KV cache: 0 blocks (or k copied)", 11, 600, TEAL))
    for idx in range(12):
        fill_b = TEAL_LIGHT if idx < 3 else "#ffffff"
        stroke_b = TEAL if idx < 3 else BORDER
        dash_b = "" if idx < 3 else ' stroke-dasharray="2 2"'
        out.append(f'<rect x="{562 + idx * 14}" y="264" width="11.5" height="22" rx="2" fill="{fill_b}" stroke="{stroke_b}" stroke-width="0.9"{dash_b}/>')
    out.append(txt(754, 256, "Compute: short busy phase", 11, 600, INK_BODY))
    out.append(f'<rect x="754" y="264" width="76" height="22" rx="4" fill="{AMBER_LIGHT}" stroke="{AMBER}" stroke-width="1"/>')
    out.append(txt(792, 279, "B busy", 10, 600, AMBER_DARK, "middle"))
    out.append(f'<rect x="836" y="264" width="84" height="22" rx="4" fill="#ffffff" stroke="{BORDER}" stroke-width="1" stroke-dasharray="3 2"/>')
    out.append(txt(878, 279, "ready earlier", 10, 500, INK_MUTED, "middle"))

    # Bottom Three Action Cards
    cards = [
        (
            "1", "Wait on Worker A", "Local reuse · A/12", SAPPHIRE, SAPPHIRE_SOFT, SAPPHIRE_BORDER,
            "Reuse all 12 cached blocks locally on A.",
            "Sends 0 bytes; pays A's compute queue wait, then prefills only the uncached tail.",
            "wait",
        ),
        (
            "2", "Recompute on Worker B", "Cold prefill · B/0", AMBER, AMBER_SOFT, AMBER_BORDER,
            "Skip KV transfer; send 0 bytes to B.",
            "Avoids A's queue and link contention; pays full cold prefill of prefix + tail on B.",
            "recompute",
        ),
        (
            "3", "Partial or Full Transfer A → B", "Prefix copy · B/k (1 <= k <= 12)", TEAL, TEAL_SOFT, TEAL_BORDER,
            "Copy k blocks over the shared link to B.",
            "Overlaps copy with B's busy phase; prefills only the remaining (12 - k) suffix + tail.",
            "transfer",
        ),
    ]
    cy = 328.0
    cw = 298.0
    ch = 176.0
    for idx, (num, title, badge, accent, soft_bg, bd_col, line1, line2, kind) in enumerate(cards):
        cx = 24.0 + idx * (cw + 19.0)
        out.append(f'<rect x="{cx:.1f}" y="{cy:.1f}" width="{cw:.1f}" height="{ch:.1f}" rx="10" fill="#ffffff" stroke="{bd_col}" stroke-width="1.2"/>')
        out.append(f'<path d="M{cx + 10:.1f} {cy:.1f} H{cx + cw - 10:.1f} Q{cx + cw:.1f} {cy:.1f} {cx + cw:.1f} {cy + 6:.1f} '
                   f'V{cy + 6:.1f} H{cx:.1f} V{cy + 6:.1f} Q{cx:.1f} {cy:.1f} {cx + 10:.1f} {cy:.1f} Z" fill="{accent}"/>')
        out.append(f'<circle cx="{cx + 22:.1f}" cy="{cy + 28:.1f}" r="11" fill="{accent}"/>')
        out.append(txt(cx + 22, cy + 32, num, 11.5, 700, "#ffffff", "middle"))
        out.append(txt(cx + 40, cy + 32, title, 13.5, 700, INK_TITLE))
        out.append(f'<rect x="{cx + 14:.1f}" y="{cy + 44:.1f}" width="{cw - 28:.1f}" height="21" rx="10.5" fill="{soft_bg}" stroke="{bd_col}" stroke-width="0.9"/>')
        out.append(txt(cx + cw / 2.0, cy + 58, badge, 10.5, 700, accent, "middle"))
        out.append(txt(cx + 14, cy + 82, line1, 11, 600, INK_BODY))
        # Wrap line2 cleanly into two short lines
        words = line2.split()
        mid = len(words) // 2 + 1
        out.append(txt(cx + 14, cy + 98, " ".join(words[:mid]), 10.5, 400, INK_MUTED))
        out.append(txt(cx + 14, cy + 112, " ".join(words[mid:]), 10.5, 400, INK_MUTED))

        # Mini timeline illustration
        ty = cy + 126.0
        tx0 = cx + 14.0
        out.append(f'<rect x="{tx0:.1f}" y="{ty:.1f}" width="{cw - 28:.1f}" height="38" rx="6" fill="{SURFACE}" stroke="{BORDER}" stroke-width="0.8"/>')
        if kind == "wait":
            out.append(f'<rect x="{tx0 + 8:.1f}" y="{ty + 10:.1f}" width="136" height="18" rx="3" fill="{SAPPHIRE_LIGHT}" stroke="{SAPPHIRE}" stroke-width="1"/>')
            out.append(txt(tx0 + 76, ty + 22.5, "A queue wait", 9.5, 600, SAPPHIRE_DARK, "middle"))
            out.append(f'<rect x="{tx0 + 148:.1f}" y="{ty + 10:.1f}" width="46" height="18" rx="3" fill="{SAPPHIRE}" stroke="{SAPPHIRE}" stroke-width="1"/>')
            out.append(txt(tx0 + 171, ty + 22.5, "tail", 9.5, 700, "#ffffff", "middle"))
            out.append(txt(tx0 + 204, ty + 22.5, "→ TTFT", 10, 700, SAPPHIRE))
        elif kind == "recompute":
            out.append(f'<rect x="{tx0 + 8:.1f}" y="{ty + 10:.1f}" width="46" height="18" rx="3" fill="{SLATE_LIGHT}" stroke="{AXIS}" stroke-width="1"/>')
            out.append(txt(tx0 + 31, ty + 22.5, "B busy", 9.5, 600, SLATE, "middle"))
            out.append(f'<rect x="{tx0 + 58:.1f}" y="{ty + 10:.1f}" width="144" height="18" rx="3" fill="{AMBER_LIGHT}" stroke="{AMBER}" stroke-width="1"/>')
            out.append(txt(tx0 + 130, ty + 22.5, "cold prefill (12 + tail)", 9.5, 600, AMBER_DARK, "middle"))
            out.append(txt(tx0 + 208, ty + 22.5, "→ TTFT", 10, 700, AMBER))
        else:
            # Dual lane showing overlap of link copy and B busy phase
            out.append(txt(tx0 + 7, ty + 14, "Link", 8.5, 600, TEAL))
            out.append(f'<rect x="{tx0 + 32:.1f}" y="{ty + 4:.1f}" width="84" height="13" rx="3" fill="{TEAL_LIGHT}" stroke="{TEAL}" stroke-width="1"/>')
            out.append(txt(tx0 + 74, ty + 13.5, "copy k blocks", 8.5, 700, TEAL, "middle"))
            out.append(f'<line x1="{tx0 + 116:.1f}" y1="{ty + 17:.1f}" x2="{tx0 + 116:.1f}" y2="{ty + 21:.1f}" stroke="{TEAL}" stroke-width="1.2" stroke-dasharray="2 1"/>')
            out.append(txt(tx0 + 7, ty + 31, "GPU", 8.5, 600, SLATE))
            out.append(f'<rect x="{tx0 + 32:.1f}" y="{ty + 21:.1f}" width="64" height="13" rx="3" fill="{SLATE_LIGHT}" stroke="{AXIS}" stroke-width="1"/>')
            out.append(txt(tx0 + 64, ty + 30.5, "B busy", 8.5, 600, SLATE, "middle"))
            out.append(f'<rect x="{tx0 + 116:.1f}" y="{ty + 21:.1f}" width="92" height="13" rx="3" fill="{TEAL}" stroke="{TEAL}" stroke-width="1"/>')
            out.append(txt(tx0 + 162, ty + 30.5, "(12-k) + tail", 8.5, 700, "#ffffff", "middle"))
            out.append(txt(tx0 + 213, ty + 30.5, "→ TTFT", 9.5, 700, TEAL))

    out.append(txt(28, 526, "Conceptual architecture diagram (not an audited replay trace). A100 Llama 3 8B KV block = 512 tokens = 64 MiB (12 blocks = 768 MiB).",
                   11, 500, INK_MUTED))

    return svg_close(out)


def render_crossover_summary(audit_cache: Path) -> str:
    csv_path = audit_cache / "paper" / "crossover.csv"
    with csv_path.open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))

    def fmt_ms(ns: int) -> str:
        if ns % 1_000_000 == 0:
            return str(ns // 1_000_000)
        return f"{ns / 1_000_000:.3f}".rstrip("0").rstrip(".")

    def plural(n: int, singular: str, pl: str) -> str:
        return singular if n == 1 else pl

    by_key = {}
    for r in rows:
        w_ns = int(r["wait_ns"])
        r_ns = int(r["recompute_ns"])
        t_ns = int(r["transfer_ns"])
        times_ns = {"W": w_ns, "R": r_ns, "T": t_ns}
        min_ns = min(times_ns.values())
        tied_letters = [k for k in ("W", "R", "T") if times_ns[k] == min_ns]
        by_key[r["competing_copy"], int(r["bandwidth_mib_s"]), int(r["a_backlog_ms"])] = {
            "W_ns": w_ns,
            "R_ns": r_ns,
            "T_ns": t_ns,
            "min_ns": min_ns,
            "tied_letters": tied_letters,
            "is_tie": len(tied_letters) > 1,
            "winner": r["winner"],
        }

    bws = sorted({int(r["bandwidth_mib_s"]) for r in rows}, reverse=True)
    bls = sorted({int(r["a_backlog_ms"]) for r in rows})
    total_cells = len(bws) * len(bls)

    winner_changes = {}
    for bw in bws:
        for bl in bls:
            idle = by_key["false", bw, bl]
            comp = by_key["true", bw, bl]
            if idle["winner"] != comp["winner"]:
                winner_changes[bw, bl] = (idle, comp)

    outright_flips = {
        k: pair for k, pair in winner_changes.items()
        if not pair[0]["is_tie"] and not pair[1]["is_tie"]
    }
    tie_shifts = {
        k: pair for k, pair in winner_changes.items()
        if pair[1]["is_tie"]
    }
    assert len(outright_flips) + len(tie_shifts) == len(winner_changes)

    outright_to_wait = sum(1 for _, comp in outright_flips.values() if comp["winner"] == "wait")
    outright_to_recomp = sum(1 for _, comp in outright_flips.values() if comp["winner"] == "recompute")
    tie_codes: dict[str, int] = {}
    for _, comp in tie_shifts.values():
        tcode = "/".join(comp["tied_letters"])
        tie_codes[tcode] = tie_codes.get(tcode, 0) + 1
    tie_breakdown = ", ".join(
        f"{cnt} {tcode}" for tcode, cnt in sorted(tie_codes.items(), key=lambda kv: (-kv[1], kv[0]))
    )
    if tie_breakdown:
        tie_winners = {comp["winner"] for _, comp in tie_shifts.values()}
        tie_note = "tie-broken to Wait" if tie_winners == {"wait"} else "tie-broken in CSV"
        tie_detail = f" ({tie_breakdown}; {tie_note})"
    else:
        tie_detail = ""
    tie_shift_phrase = (
        "1 shift into an exact tie"
        if len(tie_shifts) == 1
        else f"{len(tie_shifts)} shifts into exact ties"
    )

    hl_idle = by_key["false", 12800, 100]
    hl_comp = by_key["true", 12800, 100]

    width, height = 1000, 532
    desc = (
        f"Side-by-side forced-action crossover heatmaps across {len(bws)} link bandwidths and {len(bls)} Worker A backlogs "
        f"comparing an idle link against one independent 768 MiB competing copy. Under contention, "
        f"{len(winner_changes)} of {total_cells} cells change CSV-selected winner away from Transfer: "
        f"{len(outright_flips)} outright {plural(len(outright_flips), 'flip', 'flips')} "
        f"({outright_to_wait} to Wait, {outright_to_recomp} to Recompute) and "
        f"{tie_shift_phrase}{tie_detail}. "
        f"At 12,800 MiB/s and 100 ms backlog, Transfer slows from "
        f"{fmt_ms(hl_idle['T_ns'])} ms to {fmt_ms(hl_comp['T_ns'])} ms, flipping to Recompute at {fmt_ms(hl_comp['R_ns'])} ms."
    )
    out = svg_open(width, height, "Forced-action crossover: idle link vs one competing copy", desc)
    out.append(txt(28, 36, "Forced-action crossover: idle link vs one competing copy", 19.5, 700, INK_TITLE))
    out.append(txt(28, 58, "Synthetic forced-action crossover (768 MiB prefix, B free, prefix hit 10 ms, cold compute 100 ms)", 12.5, 500, SLATE))

    # Legend strip
    ly = 83.0
    swatches = [
        (28.0, "W = Wait on A", SAPPHIRE_LIGHT, SAPPHIRE, SAPPHIRE_DARK, False),
        (140.0, "R = Recompute on B", AMBER_LIGHT, AMBER, AMBER_DARK, False),
        (286.0, "T = Transfer A → B", TEAL_LIGHT, TEAL, TEAL, False),
        (426.0, "W/T, W/R = Exact tie (Wait tie-break)", "#ffffff", SLATE, SLATE, True),
    ]
    for lx, lbl, bg, bd, fg, dashed in swatches:
        dash = ' stroke-dasharray="3 2"' if dashed else ""
        out.append(f'<rect x="{lx:.1f}" y="{ly - 12:.1f}" width="16" height="14" rx="3" fill="{bg}" stroke="{bd}" stroke-width="1.3"{dash}/>')
        out.append(txt(lx + 22, ly - 1, lbl, 11, 600, fg))
    # Contested winner-change legend
    out.append(f'<rect x="664" y="{ly - 12:.1f}" width="16" height="14" rx="3" fill="#ffffff" stroke="{INK_TITLE}" stroke-width="2.2"/>')
    out.append(txt(
        686, ly - 1,
        f"CSV winner changes ({len(winner_changes)}/{total_cells}: {len(outright_flips)} outright + {len(tie_shifts)} {plural(len(tie_shifts), 'tie', 'ties')})",
        11, 700, INK_TITLE,
    ))

    styles = {
        "wait": (SAPPHIRE_LIGHT, SAPPHIRE_BORDER, SAPPHIRE_DARK),
        "recompute": (AMBER_LIGHT, AMBER_BORDER, AMBER_DARK),
        "transfer": (TEAL_LIGHT, TEAL_BORDER, TEAL),
    }

    panels = [
        ("false", "Idle Link", "No competing copy · full link bandwidth", 24.0),
        (
            "true",
            "One Independent 768 MiB Competing Copy",
            f"Shared bandwidth · {len(winner_changes)} CSV winner {plural(len(winner_changes), 'change', 'changes')} "
            f"({len(outright_flips)} outright {plural(len(outright_flips), 'flip', 'flips')} + "
            f"{len(tie_shifts)} tie {plural(len(tie_shifts), 'shift', 'shifts')})",
            512.0,
        ),
    ]
    cell_w, cell_h, gap = 42.0, 31.0, 3.0
    card_y, card_w, card_h = 98.0, 464.0, 336.0

    for comp, p_title, p_sub, card_x in panels:
        out.append(f'<rect x="{card_x:.1f}" y="{card_y:.1f}" width="{card_w:.1f}" height="{card_h:.1f}" '
                   f'rx="10" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
        out.append(txt(card_x + 18, card_y + 25, p_title, 14, 700, INK_TITLE))
        out.append(txt(card_x + 18, card_y + 42, p_sub, 11, 500, INK_MUTED))

        gx0 = card_x + 88.0
        gy0 = card_y + 56.0
        for r_idx, bw in enumerate(bws):
            ry = gy0 + r_idx * (cell_h + gap)
            out.append(txt(gx0 - 10, ry + 20, f"{bw:,}", 11, 600 if bw == 12800 else 500,
                           INK_TITLE if bw == 12800 else INK_MUTED, "end"))
            for c_idx, bl in enumerate(bls):
                cx = gx0 + c_idx * (cell_w + gap)
                info = by_key[comp, bw, bl]
                winner = info["winner"]
                bg, bd, fg = styles[winner]
                tied_letters = info["tied_letters"]
                code = "/".join(tied_letters)
                is_tie = info["is_tie"]
                is_changed = comp == "true" and (bw, bl) in winner_changes
                is_headline = (bw, bl) == (12800, 100)

                stroke_col = INK_TITLE if is_changed else bd
                stroke_w = "2.1" if is_changed else "1"
                out.append(f'<rect x="{cx:.1f}" y="{ry:.1f}" width="{cell_w:.1f}" height="{cell_h:.1f}" rx="5" '
                           f'fill="{bg}" stroke="{stroke_col}" stroke-width="{stroke_w}">'
                           f'<title>{bw:,} MiB/s, {bl} ms backlog ({comp}): '
                           f'W={fmt_ms(info["W_ns"])} ms, R={fmt_ms(info["R_ns"])} ms, T={fmt_ms(info["T_ns"])} ms; '
                           f'winner={winner}</title></rect>')
                if is_tie:
                    out.append(f'<rect x="{cx + 2.5:.1f}" y="{ry + 2.5:.1f}" width="{cell_w - 5:.1f}" height="{cell_h - 5:.1f}" '
                               f'rx="3" fill="none" stroke="{fg}" stroke-width="0.9" stroke-dasharray="3 2" stroke-opacity="0.7"/>')
                if is_headline:
                    out.append(f'<circle cx="{cx + cell_w - 6:.1f}" cy="{ry + 6:.1f}" r="3.4" fill="{AMBER if comp == "true" else TEAL}" stroke="#ffffff" stroke-width="1"/>')

                out.append(txt(cx + cell_w / 2.0, ry + 14.5, code, 10.5 if is_tie else 11.5, 700, fg, "middle"))
                out.append(txt(cx + cell_w / 2.0, ry + 25.5, f"{fmt_ms(info['min_ns'])}ms", 8.8, 500, fg, "middle"))

        # Column labels (backlog ms)
        col_y = gy0 + len(bws) * (cell_h + gap) + 14
        for c_idx, bl in enumerate(bls):
            cx = gx0 + c_idx * (cell_w + gap) + cell_w / 2.0
            out.append(txt(cx, col_y, str(bl), 11, 700 if bl == 100 else 500,
                           INK_TITLE if bl == 100 else INK_MUTED, "middle"))
        out.append(txt(gx0 + (len(bls) * (cell_w + gap) - gap) / 2.0, col_y + 20, "Worker A backlog (ms)", 11.5, 600, INK_BODY, "middle"))
        out.append(txt(card_x + 20, gy0 + (len(bws) * (cell_h + gap)) / 2.0, "Link bandwidth (MiB/s)", 11.5, 600, INK_BODY, "middle",
                       f'transform="rotate(-90 {card_x + 20:.1f} {gy0 + (len(bws) * (cell_h + gap)) / 2.0:.1f})"'))

    # Bottom headline callout card
    fy = 448.0
    out.append(f'<rect x="24" y="{fy:.1f}" width="952" height="66" rx="8" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(f'<rect x="24" y="{fy:.1f}" width="4.5" height="66" rx="2.25" fill="{AMBER}"/>')
    out.append(txt(40, fy + 21, "Headline point (12,800 MiB/s, 100 ms A backlog, marked with corner dot):", 12, 700, INK_TITLE))
    out.append(txt(40, fy + 39,
                   f"Transfer slows from {fmt_ms(hl_idle['T_ns'])} ms (idle) to {fmt_ms(hl_comp['T_ns'])} ms (competing copy), "
                   f"flipping the winner to Recompute ({fmt_ms(hl_comp['R_ns'])} ms; Wait is {fmt_ms(hl_comp['W_ns'])} ms).",
                   11.5, 600, AMBER_DARK))
    out.append(txt(40, fy + 56,
                   f"Grid summary: {len(winner_changes)}/{total_cells} CSV winner {plural(len(winner_changes), 'change', 'changes')} away from Transfer: "
                   f"{len(outright_flips)} outright {plural(len(outright_flips), 'flip', 'flips')} "
                   f"({outright_to_wait} to Wait, {outright_to_recomp} to Recompute) and "
                   f"{tie_shift_phrase}{tie_detail}.",
                   11, 500, SLATE))

    return svg_close(out)


def render_trace_funnel_calibration(audit_cache: Path, repo_root: Path) -> str:
    cfg_path = repo_root / "experiments" / "followup-v1.toml"
    rep_raw = json.loads((audit_cache / "replication.json").read_text(encoding="utf-8"))
    _, rep_pooled, *_ = replication.collect(rep_raw, cfg_path)
    cont = {r["trace"]: r for r in rep_pooled if r["protocol"] == "continuous"}

    tm_raw = json.loads((audit_cache / "trace-matrix.json").read_text(encoding="utf-8"))
    tm_tables = trace_matrix.collect(tm_raw, cfg_path)
    cal = {
        (r["trace"], r["model"]): r
        for r in tm_tables["calibration"]
        if r["block"] == "pooled"
    }

    conv_f, tool_f = cont["conversation"], cont["toolagent"]
    conv_ser, conv_sch = cal["conversation", "serial"], cal["conversation", "scheduler"]
    tool_ser, tool_sch = cal["toolagent", "serial"], cal["toolagent", "scheduler"]

    width, height = 1040, 488
    desc = (
        f"Two-panel trace diagnosis on the qualified A100 continuous replay. "
        f"Left panel shows the contention funnel for Conversation (n={conv_f['offered']:,}) and "
        f"Tool/agent (n={tool_f['offered']:,}): feasible remote plans ({conv_f['remote_plan']}, {tool_f['remote_plan']}), "
        f"independent overlap ({conv_f['contested']}, {tool_f['contested']}), TTFT exposed ({conv_f['exposed']}, {tool_f['exposed']}), "
        f"and shadow flips ({conv_f['flip']}, {tool_f['flip']}). Right panel shows same-action median absolute TTFT error "
        f"dropping from {conv_ser['absolute_error_median_ms']:,.1f} to {conv_sch['absolute_error_median_ms']:.1f} ms on Conversation "
        f"and from {tool_ser['absolute_error_median_ms']:,.1f} to {tool_sch['absolute_error_median_ms']:.1f} ms on Tool/agent "
        f"(excluding {tool_ser['without_first_token']} absent first tokens)."
    )
    out = svg_open(width, height, "Qualified trace contention funnel and TTFT calibration error", desc)
    out.append(txt(28, 36, "Why link forecasts tied and compute forecasts mattered on qualified traces", 19.5, 700, INK_TITLE))
    out.append(txt(28, 58, "Qualified A100 trace subset (1x continuous replay) · 26 matched 60 s cohorts · no retuning", 12.5, 500, SLATE))

    # ==================== PANEL A: Held-Out Continuous Contention Funnel ====================
    pa_x, pa_y, pa_w, pa_h = 24.0, 76.0, 506.0, 392.0
    out.append(f'<rect x="{pa_x:.1f}" y="{pa_y:.1f}" width="{pa_w:.1f}" height="{pa_h:.1f}" '
               f'rx="10" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(txt(pa_x + 18, pa_y + 26, "A. Held-out continuous contention funnel", 14.5, 700, INK_TITLE))
    out.append(txt(pa_x + 18, pa_y + 44, "Log10(count + 1) bar scale · exact counts and % of offered shown", 11, 500, INK_MUTED))

    # Legend inside Panel A
    out.append(f'<circle cx="{pa_x + 24:.1f}" cy="{pa_y + 62:.1f}" r="4.5" fill="{SAPPHIRE}"/>')
    out.append(txt(pa_x + 34, pa_y + 66, f"Conversation (n = {conv_f['offered']:,})", 11.5, 600, SAPPHIRE))
    out.append(f'<circle cx="{pa_x + 216:.1f}" cy="{pa_y + 62:.1f}" r="4.5" fill="{AMBER}"/>')
    out.append(txt(pa_x + 226, pa_y + 66, f"Tool/agent (n = {tool_f['offered']:,})", 11.5, 600, AMBER))

    fx0, fx1 = pa_x + 162.0, pa_x + 394.0
    fy_top, fy_bot = pa_y + 82.0, pa_y + 336.0
    log_max = math.log10(10000.0 + 1.0)

    def sx_log(n: int) -> float:
        return fx0 + (fx1 - fx0) * (math.log10(n + 1.0) / log_max)

    # Vertical log gridlines
    for tick in (0, 10, 100, 1000, 10000):
        xx = sx_log(tick)
        out.append(f'<line x1="{xx:.2f}" y1="{fy_top:.1f}" x2="{xx:.2f}" y2="{fy_bot:.1f}" '
                   f'stroke="{AXIS if tick == 0 else GRID}" stroke-width="{1.4 if tick == 0 else 1}"/>')
        tick_lbl = "0" if tick == 0 else (f"{tick // 1000}k" if tick >= 1000 else str(tick))
        out.append(txt(xx, fy_bot + 16, tick_lbl, 10.5, 600 if tick == 0 else 500, INK_MUTED, "middle"))
    out.append(txt((fx0 + fx1) / 2.0, fy_bot + 36, "Measured arrivals (log10 scale)", 11.5, 600, INK_BODY, "middle"))

    stages = [
        ("Offered arrivals", conv_f["offered"], tool_f["offered"], False),
        ("Feasible remote plan", conv_f["remote_plan"], tool_f["remote_plan"], True),
        ("Independent overlap", conv_f["contested"], tool_f["contested"], True),
        ("TTFT exposed", conv_f["exposed"], tool_f["exposed"], False),
        ("Shadow flips", conv_f["flip"], tool_f["flip"], False),
    ]
    step_y = (fy_bot - fy_top) / len(stages)
    for idx, (s_lbl, c_val, t_val, show_pct) in enumerate(stages):
        yc = fy_top + (idx + 0.5) * step_y
        if idx > 0:
            out.append(f'<line x1="{pa_x + 14:.1f}" y1="{fy_top + idx * step_y:.1f}" '
                       f'x2="{pa_x + pa_w - 14:.1f}" y2="{fy_top + idx * step_y:.1f}" stroke="{GRID}" stroke-width="0.8"/>')
        out.append(txt(fx0 - 12, yc + 4, s_lbl, 11.5, 700 if c_val == 0 and t_val == 0 else 600, INK_BODY, "end"))

        for dy, val, denom, col in ((-10.0, c_val, conv_f["offered"], SAPPHIRE), (7.0, t_val, tool_f["offered"], AMBER)):
            if val > 0:
                bw = sx_log(val) - fx0
                out.append(f'<rect x="{fx0:.2f}" y="{yc + dy - 6:.2f}" width="{bw:.2f}" height="13" rx="3" fill="{col}"/>')
                pct = f" ({100.0 * val / denom:.1f}%)" if show_pct else ""
                out.append(txt(fx0 + bw + 6, yc + dy + 4, f"{val:,}{pct}", 10.5, 600, col))
            else:
                out.append(f'<circle cx="{fx0:.2f}" cy="{yc + dy + 0.5:.2f}" r="3.4" fill="{col}"/>')
                out.append(f'<rect x="{fx0 + 10:.1f}" y="{yc + dy - 7.5:.2f}" width="44" height="15" rx="7.5" '
                           f'fill="#ffffff" stroke="{BORDER}" stroke-width="0.9"/>')
                out.append(txt(fx0 + 32, yc + dy + 3.5, "0 (0%)", 9.5, 700, col, "middle"))

    # ==================== PANEL B: Same-Action TTFT Calibration Error ====================
    pb_x, pb_y, pb_w, pb_h = 548.0, 76.0, 468.0, 392.0
    out.append(f'<rect x="{pb_x:.1f}" y="{pb_y:.1f}" width="{pb_w:.1f}" height="{pb_h:.1f}" '
               f'rx="10" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(txt(pb_x + 18, pb_y + 26, "B. Same-action TTFT calibration error", 14.5, 700, INK_TITLE))
    out.append(txt(pb_x + 18, pb_y + 44, "Median absolute error on executed reference action (log10 ms)", 11, 500, INK_MUTED))

    # Legend inside Panel B (Slate vs Teal to stay distinct from Panel A trace colors)
    out.append(f'<rect x="{pb_x + 18:.1f}" y="{pb_y + 55:.1f}" width="12" height="12" rx="2.5" fill="{SLATE}"/>')
    out.append(txt(pb_x + 36, pb_y + 65, "Serial forecast", 11.5, 600, SLATE))
    out.append(f'<rect x="{pb_x + 162:.1f}" y="{pb_y + 55:.1f}" width="12" height="12" rx="2.5" fill="{TEAL}"/>')
    out.append(txt(pb_x + 180, pb_y + 65, "Scheduler-aware forecast", 11.5, 600, TEAL))

    bx0, bx1 = pb_x + 74.0, pb_x + pb_w - 24.0
    by0, by1 = pb_y + 84.0, pb_y + 314.0
    y_lo_log, y_hi_log = math.log10(10.0), math.log10(35000.0)

    def sy_cal(ms: float) -> float:
        return by1 - (by1 - by0) * ((math.log10(ms) - y_lo_log) / (y_hi_log - y_lo_log))

    out.append(f'<rect x="{bx0:.1f}" y="{by0:.1f}" width="{bx1 - bx0:.1f}" height="{by1 - by0:.1f}" '
               f'fill="#ffffff" stroke="{BORDER}" stroke-width="1"/>')

    for tick in (10, 100, 1000, 10000):
        yy = sy_cal(tick)
        out.append(f'<line x1="{bx0:.1f}" y1="{yy:.2f}" x2="{bx1:.1f}" y2="{yy:.2f}" stroke="{GRID}" stroke-width="1"/>')
        out.append(txt(bx0 - 8, yy + 3.8, f"{tick:,}", 10.5, 500, INK_MUTED, "end"))

    out.append(txt(pb_x + 20, (by0 + by1) / 2.0, "Median |pred - obs| (ms)", 11.5, 600, INK_BODY, "middle",
                   f'transform="rotate(-90 {pb_x + 20:.1f} {(by0 + by1) / 2.0:.1f})"'))

    groups = [
        ("Conversation", SAPPHIRE, conv_ser["absolute_error_median_ms"], conv_sch["absolute_error_median_ms"],
         conv_ser["with_first_token"], conv_ser["without_first_token"]),
        ("Tool/agent", AMBER, tool_ser["absolute_error_median_ms"], tool_sch["absolute_error_median_ms"],
         tool_ser["with_first_token"], tool_ser["without_first_token"]),
    ]
    bar_w = 54.0
    gap_bars = 14.0
    centers = [bx0 + (bx1 - bx0) * 0.27, bx0 + (bx1 - bx0) * 0.73]

    for cx, (g_name, g_col, ser_ms, sch_ms, with_tok, absent_tok) in zip(centers, groups, strict=True):
        x_ser = cx - bar_w - gap_bars / 2.0
        x_sch = cx + gap_bars / 2.0
        y_ser = sy_cal(ser_ms)
        y_sch = sy_cal(sch_ms)

        out.append(f'<rect x="{x_ser:.2f}" y="{y_ser:.2f}" width="{bar_w:.1f}" height="{by1 - y_ser:.2f}" rx="4" fill="{SLATE}"/>')
        out.append(txt(x_ser + bar_w / 2.0, y_ser - 6, f"{ser_ms:,.1f} ms", 10.5, 700, SLATE, "middle"))

        out.append(f'<rect x="{x_sch:.2f}" y="{y_sch:.2f}" width="{bar_w:.1f}" height="{by1 - y_sch:.2f}" rx="4" fill="{TEAL}"/>')
        out.append(txt(x_sch + bar_w / 2.0, y_sch - 6, f"{sch_ms:,.1f} ms", 10.5, 700, TEAL, "middle"))

        # Reduction factor pill cleanly above the shorter scheduler-aware bar
        ratio = ser_ms / sch_ms
        pill_y = y_sch - 44.0
        out.append(f'<rect x="{x_sch - 4:.2f}" y="{pill_y:.2f}" width="{bar_w + 8:.1f}" height="20" rx="10" '
                   f'fill="{TEAL_SOFT}" stroke="{TEAL_BORDER}" stroke-width="1"/>')
        out.append(txt(x_sch + bar_w / 2.0, pill_y + 13.5, f"{ratio:.0f}x lower", 10, 700, TEAL, "middle"))

        # Group label with subtle trace color bar
        out.append(txt(cx, by1 + 20, g_name, 12, 700, INK_TITLE, "middle"))
        out.append(f'<rect x="{cx - 28:.1f}" y="{by1 + 25:.1f}" width="56" height="3" rx="1.5" fill="{g_col}"/>')
        sub_tok = f"n = {with_tok:,}" if absent_tok == 0 else f"n = {with_tok:,} ({absent_tok} absent)"
        out.append(txt(cx, by1 + 41, sub_tok, 10, 500, INK_MUTED, "middle"))

    out.append(txt(pb_x + 18, pb_y + pb_h - 14,
                   f"Tool/agent excludes {tool_ser['without_first_token']} absent first tokens; neither scorer sees future arrivals or outputs.",
                   10.2, 500, INK_MUTED))

    return svg_close(out)


def _compute_qualification(repo_root: Path) -> list[dict]:
    paper_toml = repo_root / "experiments" / "paper.toml"
    cfg = tomllib.loads(paper_toml.read_text(encoding="utf-8"))
    results = []

    def audit_stream(records: list[dict]) -> tuple[int, int]:
        seen: set[tuple[int, ...]] = set()
        reusable = 0
        for rec in records:
            full_blocks = rec["input_length"] // 512
            hashes = rec["hash_ids"][:full_blocks]
            prefix: tuple[int, ...] = ()
            matched = 0
            for h in hashes:
                nxt = (*prefix, h)
                if nxt in seen:
                    matched += 1
                    prefix = nxt
                else:
                    break
            reusable += matched * 512
            prefix = ()
            for h in hashes:
                prefix = (*prefix, h)
                seen.add(prefix)
        return len(records), reusable

    for trace, label in (("conversation", "Conversation"), ("toolagent", "Tool/agent")):
        entry = cfg["mooncake"][trace]
        trace_path = (paper_toml.parent / entry["path"]).resolve()
        raw = trace_path.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        if digest != entry["sha256"]:
            raise ValueError(f"{trace_path}: SHA-256 mismatch against experiments/paper.toml")
        all_recs = [json.loads(line) for line in raw.splitlines()]
        qual_recs = [
            r for r in all_recs
            if r["input_length"] > 0 and r["output_length"] > 0 and r["input_length"] + r["output_length"] <= 8192
        ]
        all_n, all_tok = audit_stream(all_recs)
        qual_n, qual_tok = audit_stream(qual_recs)
        results.append({
            "trace": trace,
            "label": label,
            "qual_req": qual_n,
            "all_req": all_n,
            "req_pct": 100.0 * qual_n / all_n,
            "qual_tok": qual_tok,
            "all_tok": all_tok,
            "tok_pct": 100.0 * qual_tok / all_tok,
        })
    return results


def render_a100_qualification(repo_root: Path) -> str:
    stats = _compute_qualification(repo_root)
    conv, tool = stats[0], stats[1]

    width, height = 940, 420
    desc = (
        f"Grouped horizontal bar chart comparing request retention and unlimited-history potential reusable prefix token "
        f"retention under the A100 <= 8,192 token filter. Conversation retains {conv['req_pct']:.2f}% of requests "
        f"({conv['qual_req']:,}/{conv['all_req']:,}) but only {conv['tok_pct']:.2f}% of reusable prefix tokens "
        f"({conv['qual_tok'] / 1e6:.2f}M/{conv['all_tok'] / 1e6:.2f}M). Tool/agent retains {tool['req_pct']:.2f}% of "
        f"requests ({tool['qual_req']:,}/{tool['all_req']:,}) and {tool['tok_pct']:.2f}% of reusable prefix tokens "
        f"({tool['qual_tok'] / 1e6:.2f}M/{tool['all_tok'] / 1e6:.2f}M)."
    )
    out = svg_open(width, height, "A100 qualification filter: request vs reusable prefix retention", desc)
    out.append(txt(28, 36, "A100 qualification filter: requests retained vs reusable prefix tokens retained", 19, 700, INK_TITLE))
    out.append(txt(28, 58, "Mooncake FAST'25 trace audit · Llama 3 8B <= 8,192 token filter (input + output) · unlimited-history potential reuse", 12, 500, SLATE))

    # Legend strip
    ly = 83.0
    out.append(f'<rect x="28" y="{ly - 11:.1f}" width="14" height="12" rx="3" fill="{SAPPHIRE}"/>')
    out.append(txt(48, ly, "Requests retained", 11.5, 600, SAPPHIRE))
    out.append(f'<rect x="200" y="{ly - 11:.1f}" width="14" height="12" rx="3" fill="{TEAL}"/>')
    out.append(txt(220, ly, "Unlimited-history potential reusable prefix tokens retained", 11.5, 600, TEAL))
    out.append(f'<rect x="614" y="{ly - 11:.1f}" width="14" height="12" rx="3" fill="{SLATE_LIGHT}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(txt(634, ly, "Excluded (> 8,192 tokens)", 11.5, 500, INK_MUTED))

    # Main chart card
    card_x, card_y, card_w, card_h = 24.0, 98.0, 892.0, 246.0
    out.append(f'<rect x="{card_x:.1f}" y="{card_y:.1f}" width="{card_w:.1f}" height="{card_h:.1f}" '
               f'rx="10" fill="#ffffff" stroke="{BORDER}" stroke-width="1"/>')

    px0, px1 = 166.0, 666.0
    py_top, py_bot = card_y + 34.0, card_y + 204.0

    def sx(pct: float) -> float:
        return px0 + (px1 - px0) * (pct / 100.0)

    # Vertical gridlines (0..100%)
    for pct in range(0, 101, 20):
        xx = sx(pct)
        out.append(f'<line x1="{xx:.1f}" y1="{py_top:.1f}" x2="{xx:.1f}" y2="{py_bot:.1f}" '
                   f'stroke="{AXIS if pct == 0 else GRID}" stroke-width="{1.4 if pct == 0 else 1}"/>')
        out.append(txt(xx, py_bot + 18, f"{pct}%", 11, 600 if pct in (0, 100) else 500, INK_MUTED, "middle"))

    out.append(txt((px0 + px1) / 2.0, card_y + card_h - 8, "Share of full Mooncake trace retained under <= 8,192 token limit", 11, 600, SLATE, "middle"))
    out.append(txt(682, card_y + 22, "Retained share & exact count", 11, 700, INK_MUTED))

    row_bases = [card_y + 44.0, card_y + 130.0]
    for idx, (row, y0) in enumerate(zip(stats, row_bases, strict=True)):
        if idx > 0:
            out.append(f'<line x1="38" y1="{y0 - 16:.1f}" x2="902" y2="{y0 - 16:.1f}" stroke="{GRID}" stroke-width="1"/>')

        accent = SAPPHIRE if row["trace"] == "conversation" else AMBER
        out.append(f'<rect x="38" y="{y0 + 2:.1f}" width="4" height="54" rx="2" fill="{accent}"/>')
        out.append(txt(50, y0 + 24, row["label"], 14, 700, INK_TITLE))
        out.append(txt(50, y0 + 42, f"{row['all_req']:,} total reqs", 11, 500, INK_MUTED))

        # Bar 1: Requests retained
        by1 = y0 + 2.0
        out.append(f'<rect x="{px0:.1f}" y="{by1:.1f}" width="{px1 - px0:.1f}" height="22" rx="5" fill="{SLATE_LIGHT}"/>')
        bw1 = sx(row["req_pct"]) - px0
        out.append(f'<rect x="{px0:.1f}" y="{by1:.1f}" width="{bw1:.2f}" height="22" rx="5" fill="{SAPPHIRE}"/>')
        out.append(txt(682, by1 + 15, f"{row['req_pct']:.2f}%  ({row['qual_req']:,} / {row['all_req']:,})", 11.5, 700, SAPPHIRE))

        # Bar 2: Reusable prefix tokens retained
        by2 = y0 + 32.0
        out.append(f'<rect x="{px0:.1f}" y="{by2:.1f}" width="{px1 - px0:.1f}" height="22" rx="5" fill="{SLATE_LIGHT}"/>')
        bw2 = sx(row["tok_pct"]) - px0
        out.append(f'<rect x="{px0:.1f}" y="{by2:.1f}" width="{bw2:.2f}" height="22" rx="5" fill="{TEAL}"/>')
        tok_txt = f"{row['tok_pct']:.2f}%  ({row['qual_tok'] / 1e6:.2f}M / {row['all_tok'] / 1e6:.2f}M)"
        out.append(txt(682, by2 + 15, tok_txt, 11.5, 700, TEAL))

        # Callout inside excluded track for Conversation prefix drop
        if row["trace"] == "conversation":
            excl_pct = 100.0 - row["tok_pct"]
            cx_pill = px0 + bw2 + (px1 - px0 - bw2) / 2.0
            out.append(f'<rect x="{cx_pill - 84:.1f}" y="{by2 + 2:.1f}" width="168" height="18" rx="9" '
                       f'fill="{AMBER_SOFT}" stroke="{AMBER_BORDER}" stroke-width="1"/>')
            out.append(txt(cx_pill, by2 + 14.5, f"{excl_pct:.1f}% of reusable tokens excluded", 10, 700, AMBER, "middle"))

    # Methodological footer banner
    fy = 358.0
    out.append(f'<rect x="24" y="{fy:.1f}" width="892" height="44" rx="8" fill="{SURFACE}" stroke="{BORDER}" stroke-width="1"/>')
    out.append(f'<rect x="24" y="{fy:.1f}" width="4.5" height="44" rx="2.25" fill="{AMBER}"/>')
    out.append(txt(40, fy + 18, "Subset scope: qualified trace results apply only to requests with input + output <= 8,192 tokens, not full Mooncake releases.", 11.5, 600, INK_TITLE))
    out.append(txt(40, fy + 35, "Reusable prefix audit counts ordered full 512-token prefix blocks shared with any earlier request from empty history (excluded requests are neither donors nor consumers).", 10.5, 400, SLATE))

    return svg_close(out)


def build_figures(audit_cache: Path, repo_root: Path, selected: set[str] | None = None) -> dict[str, str]:
    generators = {
        "overlap-forced-boundary.svg": lambda: render_overlap_forced_boundary(audit_cache),
        "overlap-source-forced-boundary.svg": lambda: render_overlap_source_forced_boundary(audit_cache),
        "overlap-source-paired-tradeoffs.svg": lambda: render_overlap_source_paired_tradeoffs(audit_cache),
        "kv-routing-overview.svg": render_kv_routing_overview,
        "crossover-summary.svg": lambda: render_crossover_summary(audit_cache),
        "trace-funnel-calibration.svg": lambda: render_trace_funnel_calibration(audit_cache, repo_root),
        "a100-qualification.svg": lambda: render_a100_qualification(repo_root),
    }
    if selected is not None:
        unknown = selected - set(generators)
        if unknown:
            raise ValueError(f"Unknown figure(s): {', '.join(sorted(unknown))}")
        names = [name for name in generators if name in selected]
    else:
        names = list(generators)
    return {name: generators[name]() for name in names}


def main() -> None:
    default_root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "output_dir",
        nargs="?",
        type=Path,
        default=None,
        help="destination directory for rendered SVGs (default: experiments/figures)",
    )
    parser.add_argument(
        "--audit-cache",
        type=Path,
        default=default_root / "target" / "audit-cache",
        help="directory holding cached simulator audit JSON/CSV outputs",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=default_root,
        help="repository root containing experiments/paper.toml and data/mooncake/",
    )
    parser.add_argument(
        "--figure",
        action="append",
        dest="figures",
        help="render only the named SVG file (may be repeated)",
    )
    args = parser.parse_args()
    out_dir = args.output_dir or (args.repo_root / "experiments" / "figures")
    selected = set(args.figures) if args.figures else None
    rendered = build_figures(args.audit_cache, args.repo_root, selected)
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, content in rendered.items():
        if "\u2014" in content:
            raise ValueError(f"{name}: em dash (U+2014) detected in generated SVG")
        (out_dir / name).write_text(content, encoding="utf-8", newline="\n")
    print(f"Rendered {len(rendered)} SVG figures into {out_dir}")


if __name__ == "__main__":
    main()
