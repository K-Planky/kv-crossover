"""Unit tests for SVG figure generation, determinism, accessibility, and formatting."""
from __future__ import annotations

import csv
import hashlib
import json
import re
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

import render_figures

REPO_ROOT = Path(__file__).resolve().parents[2]
FIGURES_DIR = REPO_ROOT / "experiments" / "figures"
SCRIPTS_DIR = REPO_ROOT / "experiments" / "scripts"
SVG_NS = "{http://www.w3.org/2000/svg}"

EXPECTED_FIGURES = (
    "a100-qualification.svg",
    "crossover-summary.svg",
    "designed-atlas.svg",
    "kv-routing-overview.svg",
    "overlap-forced-boundary.svg",
    "overlap-source-forced-boundary.svg",
    "overlap-source-paired-tradeoffs.svg",
    "replication-deltas.svg",
    "trace-funnel-calibration.svg",
    "trace-matrix-contrasts.svg",
)


def assert_valid_svg(test: unittest.TestCase, svg_text: str, name: str) -> ET.Element:
    test.assertNotIn("\u2014", svg_text, f"{name}: em dash (U+2014) is forbidden")
    test.assertIsNone(
        re.search(r"\bS\d{2}\b", svg_text),
        f"{name}: internal step code must not appear in SVG",
    )
    root = ET.fromstring(svg_text)
    test.assertEqual(root.tag, f"{SVG_NS}svg", f"{name}: root tag must be <svg>")
    test.assertEqual(root.attrib.get("role"), "img", f"{name}: missing role='img'")
    test.assertEqual(
        root.attrib.get("aria-labelledby"),
        "title desc",
        f"{name}: missing aria-labelledby='title desc'",
    )
    for attr in ("width", "height", "viewBox"):
        test.assertTrue(root.attrib.get(attr), f"{name}: missing {attr}")
    title = root.find(f"{SVG_NS}title")
    desc = root.find(f"{SVG_NS}desc")
    test.assertIsNotNone(title, f"{name}: missing <title>")
    test.assertIsNotNone(desc, f"{name}: missing <desc>")
    test.assertEqual(title.attrib.get("id"), "title", f"{name}: title id must be 'title'")
    test.assertEqual(desc.attrib.get("id"), "desc", f"{name}: desc id must be 'desc'")
    test.assertTrue((title.text or "").strip(), f"{name}: empty <title>")
    test.assertTrue((desc.text or "").strip(), f"{name}: empty <desc>")
    return root


class FigureTests(unittest.TestCase):
    def test_checked_in_figures_exist_valid_and_no_em_dash(self):
        actual = sorted(p.name for p in FIGURES_DIR.glob("*.svg"))
        self.assertEqual(actual, sorted(EXPECTED_FIGURES))
        parsed: dict[str, tuple[str, ET.Element]] = {}
        for name in EXPECTED_FIGURES:
            svg_text = (FIGURES_DIR / name).read_text(encoding="utf-8")
            parsed[name] = (svg_text, assert_valid_svg(self, svg_text, name))

        crossover_svg, crossover_root = parsed["crossover-summary.svg"]
        crossover_text = "".join(crossover_root.itertext())
        self.assertIn("CSV winner changes (12/56: 7 outright + 5 ties)", crossover_text)
        self.assertIn("12 CSV winner changes (7 outright flips + 5 tie shifts)", crossover_text)
        self.assertIn(
            "7 outright flips (3 to Wait, 4 to Recompute) and 5 shifts into exact ties (3 W/T, 2 W/R; tie-broken to Wait)",
            crossover_text,
        )
        self.assertNotIn("8 to Wait", crossover_svg)

        trace_svg, trace_root = parsed["trace-funnel-calibration.svg"]
        self.assertNotIn("TTFT target", trace_svg)
        self.assertNotIn("TTFT target", "".join(trace_root.itertext()))

        source_svg, source_root = parsed["overlap-source-forced-boundary.svg"]
        source_text = "".join(source_root.itertext())
        self.assertIn("Practical win (>= +20 ms)", source_text)
        self.assertNotIn("> +20 ms", source_text)
        self.assertNotIn("&gt; +20 ms", source_svg)
        self.assertNotIn("> +20 ms", source_svg)

    def test_python_scripts_have_no_em_dashes(self):
        for name in (
            "designed_atlas.py",
            "replication.py",
            "trace_matrix.py",
            "render_figures.py",
            "test_figures.py",
        ):
            content = (SCRIPTS_DIR / name).read_text(encoding="utf-8")
            self.assertNotIn("\u2014", content, f"{name}: em dash (U+2014) is forbidden")

    def test_conceptual_overview_is_deterministic_and_valid(self):
        first = render_figures.render_kv_routing_overview()
        second = render_figures.render_kv_routing_overview()
        self.assertEqual(first, second)
        assert_valid_svg(self, first, "kv-routing-overview.svg")
        self.assertIn("Conceptual architecture diagram", first)

    def test_crossover_renderer_marks_ties_and_flips_deterministically(self):
        with tempfile.TemporaryDirectory() as tmp:
            paper_dir = Path(tmp) / "paper"
            paper_dir.mkdir()
            rows = [
                # Idle: (12800, 40) differs by 1 ns (same whole ms 70 -> NOT a tie);
                # (12800, 60) and (12800, 100) are uniquely fastest Transfer.
                ("false", 40, 12800, 70_000_000, 100_000_000, 70_000_001, "wait"),
                ("false", 60, 12800, 70_000_000, 100_000_000, 50_000_000, "transfer"),
                ("false", 100, 12800, 110_000_000, 100_000_000, 70_000_000, "transfer"),
                # Competing: (12800, 60) shifts from Transfer into exact W/T tie;
                # (12800, 100) flips outright from Transfer to Recompute.
                ("true", 40, 12800, 70_000_000, 100_000_000, 130_000_000, "wait"),
                ("true", 60, 12800, 70_000_000, 100_000_000, 70_000_000, "wait"),
                ("true", 100, 12800, 110_000_000, 100_000_000, 130_000_000, "recompute"),
            ]
            with (paper_dir / "crossover.csv").open("w", newline="", encoding="utf-8") as f:
                w = csv.writer(f)
                w.writerow([
                    "competing_copy", "a_backlog_ms", "bandwidth_mib_s",
                    "wait_ns", "recompute_ns", "transfer_ns", "winner",
                ])
                w.writerows(rows)
            svg1 = render_figures.render_crossover_summary(Path(tmp))
            svg2 = render_figures.render_crossover_summary(Path(tmp))
            self.assertEqual(svg1, svg2)
            root = assert_valid_svg(self, svg1, "crossover-summary-synthetic.svg")
            text_nodes = [el.text or "" for el in root.findall(f".//{SVG_NS}text")]
            # Only the exact nanosecond tie at (12800, 60) competing is labeled W/T;
            # the 1 ns difference at (12800, 40) idle is NOT treated as a tie.
            self.assertEqual(text_nodes.count("W/T"), 1)
            full_text = "".join(root.itertext())
            self.assertIn("CSV winner changes (2/3: 1 outright + 1 tie)", full_text)
            self.assertIn("2 CSV winner changes (1 outright flip + 1 tie shift)", full_text)
            self.assertIn(
                "1 outright flip (0 to Wait, 1 to Recompute) and 1 shift into an exact tie (1 W/T; tie-broken to Wait)",
                full_text,
            )
            self.assertIn("Transfer slows from 70 ms (idle) to 130 ms (competing copy)", full_text)

    def test_qualification_audit_counts_full_blocks_and_verifies_sha256(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "experiments").mkdir()
            (root / "data" / "mooncake").mkdir(parents=True)

            conv_lines = [
                json.dumps({"timestamp": 0, "input_length": 1024, "output_length": 100, "hash_ids": [1, 2]}),
                json.dumps({"timestamp": 1, "input_length": 1024, "output_length": 100, "hash_ids": [1, 2]}),
                # Excluded (> 8192): shares [1, 2] and donates [1, 2, 3] only in full stream
                json.dumps({"timestamp": 2, "input_length": 8200, "output_length": 100, "hash_ids": [1, 2, 3]}),
            ]
            tool_lines = [
                json.dumps({"timestamp": 0, "input_length": 512, "output_length": 10, "hash_ids": [9]}),
                json.dumps({"timestamp": 1, "input_length": 512, "output_length": 10, "hash_ids": [9]}),
            ]
            conv_bytes = ("\n".join(conv_lines) + "\n").encode("utf-8")
            tool_bytes = ("\n".join(tool_lines) + "\n").encode("utf-8")
            (root / "data" / "mooncake" / "conversation_trace.jsonl").write_bytes(conv_bytes)
            (root / "data" / "mooncake" / "toolagent_trace.jsonl").write_bytes(tool_bytes)

            toml_text = (
                "[mooncake.conversation]\n"
                'path = "../data/mooncake/conversation_trace.jsonl"\n'
                f'sha256 = "{hashlib.sha256(conv_bytes).hexdigest()}"\n'
                "[mooncake.toolagent]\n"
                'path = "../data/mooncake/toolagent_trace.jsonl"\n'
                f'sha256 = "{hashlib.sha256(tool_bytes).hexdigest()}"\n'
            )
            (root / "experiments" / "paper.toml").write_text(toml_text, encoding="utf-8")

            stats = render_figures._compute_qualification(root)
            self.assertEqual(stats[0]["qual_req"], 2)
            self.assertEqual(stats[0]["all_req"], 3)
            self.assertEqual(stats[0]["qual_tok"], 1024)
            self.assertEqual(stats[0]["all_tok"], 2048)
            self.assertEqual(stats[1]["qual_req"], 2)
            self.assertEqual(stats[1]["qual_tok"], 512)

            svg1 = render_figures.render_a100_qualification(root)
            svg2 = render_figures.render_a100_qualification(root)
            self.assertEqual(svg1, svg2)
            assert_valid_svg(self, svg1, "a100-qualification-synthetic.svg")

    @unittest.skipUnless(
        (REPO_ROOT / "target" / "audit-cache" / "overlap-forced.json").exists(),
        "audit-cache not populated",
    )
    def test_rendered_figures_match_checked_in_svgs_byte_for_byte(self):
        rendered = render_figures.build_figures(REPO_ROOT / "target" / "audit-cache", REPO_ROOT)
        for name, content in rendered.items():
            on_disk = (FIGURES_DIR / name).read_text(encoding="utf-8")
            self.assertEqual(content, on_disk, f"{name}: regenerated output differs from checked-in SVG")


if __name__ == "__main__":
    unittest.main()
