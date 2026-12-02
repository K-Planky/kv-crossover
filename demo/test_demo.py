"""Comprehensive unit, integrity, determinism, and reconciliation tests for demo/."""

from __future__ import annotations

import csv
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

DEMO_DIR = Path(__file__).resolve().parent
ROOT = DEMO_DIR.parent
if str(DEMO_DIR) not in sys.path:
    sys.path.insert(0, str(DEMO_DIR))

import build as demo_build  # noqa: E402

HAND_MEASURED = """prefix_blocks,ttft_ns,delivered_bytes,neighbor_2_offset_ns
0,90000000,0,40000000
1,80000000,67108864,40000000
2,70000000,134217728,40000000
3,80000000,201326592,40000000
4,90000000,268435456,40000000
"""

HAND_SCORES = (
    "link_forecast,menu,worker,action,total_prefix_blocks,new_copy_bytes,"
    "joined_batch_count,joined_remaining_bytes,predicted_backlog_ns,"
    "predicted_blocks_ready_ns,predicted_ttft_ns,selected\n"
    "nominal,budgeted,A,wait,4,0,0,0,120000000,0,130000000,false\n"
    + "".join(
        f"{f},budgeted,B,{'recompute' if k == 0 else 'transfer'},{k},{k * 67108864},0,0,"
        f"41000000,{k * 20000000},{ms * 1000000},{'true' if k == 2 else 'false'}\n"
        for f in ("nominal", "aware")
        for k, ms in enumerate((91, 81, 71, 80, 90))
    )
)


class DemoUnitTests(unittest.TestCase):
    def test_hand_separates_forecast_observed_and_physical_units(self) -> None:
        branches, a_wait = demo_build.hand_branches(HAND_MEASURED, HAND_SCORES)
        self.assertEqual(len(branches), 5)
        self.assertEqual(a_wait["predicted_backlog_ns"], 120_000_000)
        self.assertEqual(a_wait["predicted_ttft_ns"], 130_000_000)
        fastest = min(branches, key=lambda b: b.actual_ttft_ns)
        self.assertEqual(fastest.key, "hand-B-2")
        self.assertEqual(fastest.nominal_ttft_ns, 71_000_000)
        self.assertEqual(fastest.aware_ttft_ns, 71_000_000)
        self.assertEqual(fastest.actual_ttft_ns, 70_000_000)
        self.assertEqual(fastest.new_bytes, 128 * demo_build.MIB)
        self.assertEqual(fastest.joined_bytes, 0)
        neighbor = next(e for e in fastest.events if e.kind == "neighbor_token")
        self.assertEqual(neighbor.offset_ns, 40_000_000)
        self.assertEqual(neighbor.request_id, 2)

    def test_hand_missing_measurement_rejected(self) -> None:
        bad = HAND_MEASURED.replace("2,70000000,134217728,40000000\n", "")
        with self.assertRaisesRegex(ValueError, "one measured row"):
            demo_build.hand_branches(bad, HAND_SCORES)

    def test_hand_wrong_neighbor_tick_rejected(self) -> None:
        bad = HAND_MEASURED.replace("70000000,134217728,40000000", "70000000,134217728,40000001")
        with self.assertRaisesRegex(ValueError, "forced work disagrees"):
            demo_build.hand_branches(bad, HAND_SCORES)

    def test_hand_mismatched_score_bytes_rejected(self) -> None:
        bad = HAND_SCORES.replace("nominal,budgeted,B,transfer,2,134217728", "nominal,budgeted,B,transfer,2,67108864")
        with self.assertRaisesRegex(ValueError, "score and physical work disagree"):
            demo_build.hand_branches(HAND_MEASURED, bad)

    def test_output_collision_does_not_clobber(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("build.collect_live") as collect:
            out = Path(tmp) / "existing-demo"
            out.mkdir()
            (out / "index.html").write_text("prior showcase", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "output already exists"):
                demo_build.build(out)
            self.assertEqual((out / "index.html").read_text(encoding="utf-8"), "prior showcase")
            collect.assert_not_called()

    def test_symlink_output_collision_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("build.collect_live") as collect:
            target = Path(tmp) / "real"
            target.mkdir()
            link = Path(tmp) / "link"
            link.symlink_to(target)
            with self.assertRaisesRegex(ValueError, "output already exists"):
                demo_build.build(link)
            collect.assert_not_called()

    def test_replay_failure_leaves_destination_clean(self) -> None:
        err = subprocess.CalledProcessError(1, "cargo")
        with tempfile.TemporaryDirectory() as tmp, patch("build.collect_live", side_effect=err):
            out = Path(tmp) / "fresh-demo"
            with self.assertRaises(subprocess.CalledProcessError):
                demo_build.build(out)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_bad_pinned_input_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            fake_root = Path(tmp)
            with self.assertRaisesRegex(ValueError, "missing pinned input"):
                demo_build.verify_pinned_inputs(fake_root)

    def test_em_dash_guard_rejects_u2014(self) -> None:
        demo_build.assert_no_em_dash("clean ascii: no em dash here", "clean")
        with self.assertRaisesRegex(ValueError, "forbidden em dash"):
            demo_build.assert_no_em_dash("bad text \u2014 here", "bad")

    def test_build_fingerprint_deterministic(self) -> None:
        fp1 = demo_build.compute_build_fingerprint(ROOT)
        fp2 = demo_build.compute_build_fingerprint(ROOT)
        self.assertEqual(fp1, fp2)
        self.assertEqual(fp1, demo_build.compute_source_fingerprint(ROOT))
        self.assertRegex(fp1, r"^[0-9a-f]{64}$")

    def test_simulator_fingerprint_matches_pinned_and_excludes_demo_ui(self) -> None:
        sim_fp = demo_build.compute_simulator_fingerprint(ROOT)
        self.assertEqual(sim_fp, demo_build.EXPECTED_SIMULATOR_FINGERPRINT)
        tracked = demo_build._tracked_simulator_relpaths(ROOT)
        self.assertNotIn("demo/build.py", tracked)
        self.assertNotIn("demo/template.html", tracked)
        self.assertIn("Cargo.lock", tracked)
        self.assertIn("src/main.rs", tracked)

    def test_save_cache_argument_and_collision_guards(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch("build.collect_live") as collect:
            existing = Path(tmp) / "existing-cache"
            existing.mkdir()
            with self.assertRaisesRegex(ValueError, "cache destination already exists"):
                demo_build.build(Path(tmp) / "out", save_cache=existing)
            with self.assertRaisesRegex(ValueError, "cannot combine --save-cache with --from-cache"):
                demo_build.build(Path(tmp) / "out", from_cache=existing, save_cache=Path(tmp) / "new-cache")
            same = Path(tmp) / "same"
            with self.assertRaisesRegex(ValueError, "distinct non-overlapping"):
                demo_build.build(same, save_cache=same)
            collect.assert_not_called()

    def test_data_fingerprint_reflects_evidence_and_artifact_changes(self) -> None:
        d1 = demo_build.compute_data_fingerprint({"k": 1}, {"a": "0" * 64})
        d2 = demo_build.compute_data_fingerprint({"k": 1}, {"a": "0" * 64})
        d3 = demo_build.compute_data_fingerprint({"k": 2}, {"a": "0" * 64})
        d4 = demo_build.compute_data_fingerprint({"k": 1}, {"a": "1" * 64})
        self.assertEqual(d1, d2)
        self.assertNotEqual(d1, d3)
        self.assertNotEqual(d1, d4)
        self.assertRegex(d1, r"^[0-9a-f]{64}$")

    def test_zero_em_dashes_in_all_demo_files(self) -> None:
        for name in ("build.py", "template.html", "index.html", "test_demo.py", "README.md"):
            path = DEMO_DIR / name
            if path.is_file():
                text = path.read_text(encoding="utf-8")
                self.assertNotIn("\u2014", text, f"Found U+2014 em dash in {path}")

    def test_zero_step_codes_in_demo_files(self) -> None:
        for name in ("build.py", "template.html", "index.html", "README.md"):
            path = DEMO_DIR / name
            if path.is_file():
                text = path.read_text(encoding="utf-8")
                found = re.findall(r"\bS\d{2}\b", text)
                self.assertEqual(found, [], f"Found internal step codes in {path}: {found}")


class DemoShowcaseReconciliationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.html = (DEMO_DIR / "index.html").read_text(encoding="utf-8")
        m = re.search(
            r'<script id="demo-data" type="application/json">(.*?)</script>',
            cls.html,
            re.DOTALL,
        )
        if not m:
            raise AssertionError("demo/index.html missing embedded demo-data JSON script")
        cls.data = json.loads(m.group(1).replace("<\\/", "</"))

    def test_offline_self_contained_and_static_fallback(self) -> None:
        self.assertNotIn("@@", self.html)
        self.assertNotRegex(self.html, r'<script[^>]+src="https?://')
        self.assertNotRegex(self.html, r'<link[^>]+href="https?://')
        self.assertNotIn("fonts.googleapis.com", self.html)
        self.assertIn("<noscript>", self.html)
        self.assertIn('id="static-fallback"', self.html)
        # Inline SVGs and scroll-wrapped table present inside static-fallback
        fb = re.search(r'<div id="static-fallback"[^>]*>(.*?)</div>\s*<main', self.html, re.DOTALL)
        self.assertIsNotNone(fb)
        self.assertIn("<svg ", fb.group(1))
        self.assertIn('class="table-scroll"', fb.group(1))
        self.assertIn('class="fallback-svg"', fb.group(1))
        # Every entry in the reading index is a real, simultaneously visible section.
        index = re.search(r'<nav class="index-band"[^>]*>(.*?)</nav>', self.html, re.DOTALL)
        self.assertIsNotNone(index)
        chapters = re.findall(r'<a href="#([^"]+)">', index.group(1))
        self.assertEqual(chapters, ["overview", "hand-challenge", "trace-1076", "traces", "overlap", "reproduce"])
        for chapter in chapters:
            section = re.search(rf'<section id="{chapter}"([^>]*)>', self.html)
            self.assertIsNotNone(section)
            self.assertNotIn('hidden', section.group(1))
        self.assertNotIn('role="tabpanel"', self.html)
        self.assertIn('id="policy-atlas">', self.html)
        self.assertIn('src: url(data:font/woff2;base64,', self.html)
        # Both source_fingerprint and data_fingerprint embedded visibly, plus simulator_fingerprint in JSON
        prov = self.data["provenance"]
        self.assertEqual(prov["simulator_fingerprint"], demo_build.EXPECTED_SIMULATOR_FINGERPRINT)
        self.assertRegex(prov["source_fingerprint"], r"^[0-9a-f]{64}$")
        self.assertRegex(prov["data_fingerprint"], r"^[0-9a-f]{64}$")
        self.assertIn(prov["source_fingerprint"], self.html)
        self.assertIn(prov["data_fingerprint"], self.html)

    def test_tab6_shell_commands_are_atomic(self) -> None:
        for cmd_id in ("cmd-followup", "cmd-qa"):
            m = re.search(rf'<pre id="{cmd_id}">(.*?)</pre>', self.html, re.DOTALL)
            self.assertIsNotNone(m, f"missing command block {cmd_id}")
            block = m.group(1).replace("&gt;", ">").replace("&amp;", "&")
            for line in block.splitlines():
                if ">" in line:
                    self.assertIn(".pending.json", line, f"non-atomic redirect in {cmd_id}: {line}")
            self.assertIn("&& mv -f", block, f"missing atomic rename in {cmd_id}")

    def test_tab1_pair_crossover_and_a100_sensitivity(self) -> None:
        pair = self.data["mooncake_pair"]
        self.assertEqual(pair["matched_blocks"], 12)
        self.assertEqual(pair["reusable_tokens"], 6144)
        self.assertEqual(pair["reusable_mib"], 768)
        self.assertEqual(pair["local_tokens"], 328)

        cx = self.data["primary"]["crossover"]
        self.assertEqual(len(cx["rows"]), 112)
        by_key = {(r["competing_copy"], r["a_backlog_ms"], r["bandwidth_mib_s"]): r for r in cx["rows"]}
        idle_100 = by_key[(False, 100, 12800)]
        cont_100 = by_key[(True, 100, 12800)]
        self.assertEqual((idle_100["wait_ns"], idle_100["recompute_ns"], idle_100["transfer_ns"]), (110_000_000, 100_000_000, 70_000_000))
        self.assertEqual((cont_100["wait_ns"], cont_100["recompute_ns"], cont_100["transfer_ns"]), (110_000_000, 100_000_000, 130_000_000))
        self.assertEqual((idle_100["wait_ms"], idle_100["recompute_ms"], idle_100["transfer_ms"]), (110.0, 100.0, 70.0))
        self.assertEqual((cont_100["wait_ms"], cont_100["recompute_ms"], cont_100["transfer_ms"]), (110.0, 100.0, 130.0))
        self.assertEqual(idle_100["csv_winner"], "transfer")
        self.assertEqual(cont_100["csv_winner"], "recompute")
        self.assertEqual(cont_100["transition"], "outright_flip")
        # Exact raw-ns ties and flip breakdown (12 CSV changes = 7 outright flips + 5 into exact ties)
        for r in cx["rows"]:
            min_ns = min(r["wait_ns"], r["recompute_ns"], r["transfer_ns"])
            raw_ties = [
                name
                for name, val in (("wait", r["wait_ns"]), ("recompute", r["recompute_ns"]), ("transfer", r["transfer_ns"]))
                if val == min_ns
            ]
            self.assertEqual(r["tied_winners"], raw_ties)
            self.assertEqual(r["is_tie"], len(raw_ties) > 1)
            self.assertEqual(r["csv_winner"], raw_ties[0])
        ties = [r for r in cx["rows"] if r["is_tie"]]
        self.assertEqual(len(ties), 13)
        summary = cx["summary"]
        self.assertEqual(summary["tie_rows"], 13)
        self.assertEqual(summary["csv_winner_changes"], 12)
        self.assertEqual(summary["outright_flips"], 7)
        self.assertEqual(summary["outright_to_wait"], 3)
        self.assertEqual(summary["outright_to_recompute"], 4)
        self.assertEqual(summary["into_exact_ties"], 5)
        self.assertEqual(summary["into_tie_wt"], 3)
        self.assertEqual(summary["into_tie_wr"], 2)
        self.assertEqual(summary["tie_resolved_same_csv"], 4)
        self.assertIn(
            "12 CSV-winner changes: 7 outright flips (3 to Wait, 4 to Recompute) + 5 shifts into exact ties (3 W/T, 2 W/R, tie-broken to Wait)",
            self.html,
        )

        sens = self.data["a100_sensitivity"]
        self.assertEqual(sens["saved_chunks"], 48)
        self.assertAlmostEqual(sens["base_saved_prefill_ms"], 834.696, places=3)
        self.assertAlmostEqual(sens["base_backlog_ms"], 73.818, places=3)
        self.assertEqual(len(sens["cells"]), 9)

    def test_tab2_and_tab3_hand_and_1076(self) -> None:
        hb = self.data["hand"]["branches"]
        self.assertEqual([b["actual_ttft_ns"] // 1_000_000 for b in hb], [90, 80, 70, 80, 90])
        self.assertEqual([b["nominal_ttft_ns"] // 1_000_000 for b in hb], [91, 81, 71, 80, 90])

        tb = self.data["trace_1076"]["branches"]
        self.assertEqual([(b["worker"], b["cut"]) for b in tb], [("A", 12), ("A", 13), ("A", 14), ("B", 14)])
        self.assertFalse(tb[1]["in_longest_menu"])  # A/13 budgeted menu only
        self.assertTrue(tb[2]["reference"])         # A/14 nominal reference
        self.assertTrue(all(not b["on_time"] and b["cohort_on_time"] == 133 and b["cohort_offered"] == 325 for b in tb))
        nb_a14 = [e["offset_ns"] for e in tb[2]["events"] if e["kind"] == "neighbor_token"]
        self.assertLess(nb_a14[0], 0)
        self.assertGreater(nb_a14[1], 0)

    def test_tab4_mooncake_traces_and_scoring(self) -> None:
        # Primary deltas all zero
        self.assertEqual(len(self.data["primary"]["deltas"]), 24)
        self.assertTrue(all(d["aware_minus_nominal_per_s"] == 0.0 for d in self.data["primary"]["deltas"]))
        # 1x boundary controls
        conv_ctrl = [c["on_time_nominal"] for c in self.data["primary"]["controls"]["conversation"]]
        tool_ctrl = [c["on_time_nominal"] for c in self.data["primary"]["controls"]["toolagent"]]
        self.assertEqual(conv_ctrl, [132, 93, 132, 80])
        self.assertEqual(tool_ctrl, [347, 0, 347, 192])
        # Qualification
        q = self.data["primary"]["qualification"]
        self.assertAlmostEqual(q["conversation"]["request_retention_pct"], 53.70, places=2)
        self.assertAlmostEqual(q["conversation"]["reusable_retention_pct"], 14.95, places=2)
        self.assertAlmostEqual(q["toolagent"]["request_retention_pct"], 77.63, places=2)
        self.assertAlmostEqual(q["toolagent"]["reusable_retention_pct"], 61.78, places=2)

        # Held-out replication: all 104 blocks tie at 0
        self.assertEqual(len(self.data["replication"]["blocks"]), 104)
        self.assertTrue(all(b["delta_goodput_rps"] == 0.0 for b in self.data["replication"]["blocks"]))

        # Continuous trace matrix primary contrast & calibration
        prim_pairs = [p for p in self.data["trace_matrix"]["pooled_pairs"] if p["is_primary"]]
        by_tr = {p["trace"]: p for p in prim_pairs}
        self.assertEqual(by_tr["conversation"]["net_on_time"], 1)
        self.assertEqual(by_tr["toolagent"]["net_on_time"], 8)
        self.assertAlmostEqual(by_tr["conversation"]["delta_receipt_gib"], -2.375, places=3)
        self.assertAlmostEqual(by_tr["toolagent"]["delta_receipt_gib"], -6.188, places=3)

        cal = {(r["trace"], r["model"]): r for r in self.data["trace_matrix"]["calibration"]}
        self.assertAlmostEqual(cal[("conversation", "serial")]["median_abs_error_ms"], 9298.0, places=1)
        self.assertAlmostEqual(cal[("conversation", "scheduler")]["median_abs_error_ms"], 15.5, places=1)
        self.assertAlmostEqual(cal[("toolagent", "serial")]["median_abs_error_ms"], 14469.5, places=1)
        self.assertAlmostEqual(cal[("toolagent", "scheduler")]["median_abs_error_ms"], 126.2, places=1)
        self.assertEqual(cal[("toolagent", "scheduler")]["without_first_token"], 35)

        # Placement regret
        pr = self.data["placement_regret"]
        self.assertEqual(len(pr), 6)
        self.assertEqual([r["other_net"] for r in pr], [-1, 4, 5, 0, -7, -10])
        self.assertAlmostEqual(pr[5]["nominal_regret_ms"], 86.881, places=3)

    def test_tab5_overlap_source_and_designed(self) -> None:
        ov = self.data["overlap_source"]
        self.assertEqual(len(ov["cells"]), 54)
        wins = [c for c in ov["cells"] if c["practical_global_win"]]
        self.assertEqual(len(wins), 7)
        prim = ov["rollup"]["primary_slice"]
        grid = ov["rollup"]["grid"]
        self.assertEqual(prim["cells"], 18)
        self.assertEqual(prim["wins"], 7)
        self.assertAlmostEqual(prim["mean_ttft_change_ms"], -76.743, places=3)
        self.assertAlmostEqual(prim["mean_drain_change_mib"], -78.222, places=3)
        self.assertEqual(grid["cells"], 54)
        self.assertAlmostEqual(grid["mean_ttft_change_ms"], -25.581, places=3)
        self.assertEqual(grid["drain_change_mib"], -1408)
        self.assertEqual(grid["on_time"], 243)
        self.assertEqual(grid["offered"], 270)

        # Headline cell: four_fifths / 4096 / 0.375 -> forced B/5 drains 576 MiB vs paired 768 -> 512 MiB
        headline = next(
            c for c in ov["cells"]
            if c["source_level"] == "four_fifths" and c["busy_prompt_tokens"] == 4096 and c["rate_gib_s"] == 0.375
        )
        self.assertEqual(headline["fastest_label"], "B/5")
        self.assertEqual(headline["paired"]["forced_budgeted_cut_drain_mib"], 576)
        self.assertEqual(headline["paired"]["longest_drain_mib"], 768)
        self.assertEqual(headline["paired"]["budgeted_drain_mib"], 512)
        self.assertAlmostEqual(headline["paired"]["probe_ttft_change_ms"], -317.679, places=3)

        # Designed 288-run atlas
        des = self.data["designed"]
        self.assertEqual(des["total_runs"], 288)
        self.assertEqual(des["total_decisions"], 2592)
        self.assertEqual(des["strict_interior_cuts"], 0)
        self.assertEqual(des["total_ttft_misses"], 522)
        self.assertEqual(des["fallbacks"], 0)

    def test_embedded_exports_valid_csv_and_svg(self) -> None:
        exp = self.data["exports"]
        prov = self.data["provenance"]
        b_rows = list(csv.DictReader(io.StringIO(exp["branches_csv"])))
        t_rows = list(csv.DictReader(io.StringIO(exp["timeline_csv"])))
        self.assertEqual(len(b_rows), 9)
        self.assertGreater(len(t_rows), 100)
        self.assertTrue(all(r["revision"] == prov["source_fingerprint"] for r in b_rows))
        self.assertTrue(all(r["data_digest"] == prov["data_fingerprint"] for r in b_rows))
        self.assertTrue(all(r["revision"] == prov["source_fingerprint"] for r in t_rows))
        self.assertTrue(all(r["data_digest"] == prov["data_fingerprint"] for r in t_rows))
        self.assertIn("<svg ", exp["hand_svg"])
        self.assertIn("<svg ", exp["trace_svg"])
        for k, v in exp.items():
            self.assertNotIn("\u2014", v, f"em dash found in export {k}")


class DemoDeterminismFromCacheTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.cache = ROOT / "target/audit-cache"
        cls.has_cache = (cls.cache / "paper/COMPLETE").is_file()
        if cls.has_cache:
            cls.paper_cfg = tomllib.loads((ROOT / demo_build.PAPER_CONFIG).read_text(encoding="utf-8"))
            cls.arrivals_by_trace, _ = demo_build.load_trace_sources(ROOT)

    def _require_cache(self) -> Path:
        if not self.has_cache:
            self.skipTest("target/audit-cache not populated")
        return self.cache

    @staticmethod
    def _mirror_cache(src: Path, dst: Path, copy_files: set[str]) -> None:
        dst.mkdir(parents=True, exist_ok=True)
        for item in src.iterdir():
            rel = item.name
            target = dst / rel
            if item.is_dir():
                target.mkdir()
                for child in item.iterdir():
                    child_rel = f"{rel}/{child.name}"
                    if child.is_dir():
                        if any(f.startswith(child_rel + "/") for f in copy_files):
                            (target / child.name).mkdir()
                            for grand in child.iterdir():
                                g_rel = f"{child_rel}/{grand.name}"
                                if g_rel in copy_files:
                                    (target / child.name / grand.name).write_bytes(grand.read_bytes())
                                else:
                                    (target / child.name / grand.name).symlink_to(grand)
                        else:
                            (target / child.name).symlink_to(child)
                    elif child_rel in copy_files:
                        (target / child.name).write_bytes(child.read_bytes())
                    else:
                        (target / child.name).symlink_to(child)
            elif rel in copy_files:
                target.write_bytes(item.read_bytes())
            else:
                target.symlink_to(item)

    def test_cache_rebuilds_are_byte_identical_to_showcase(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            out1 = Path(tmp) / "run1"
            out2 = Path(tmp) / "run2"
            demo_build.build(out1, from_cache=cache)
            demo_build.build(out2, from_cache=cache)
            names1 = sorted(p.name for p in out1.iterdir())
            names2 = sorted(p.name for p in out2.iterdir())
            self.assertEqual(names1, names2)
            for name in names1:
                self.assertEqual((out1 / name).read_bytes(), (out2 / name).read_bytes(), f"diff in {name}")
            self.assertEqual((out1 / "index.html").read_bytes(), (DEMO_DIR / "index.html").read_bytes())

    def test_save_cache_round_trip_matches_manifest_and_showcase(self) -> None:
        cache = self._require_cache()
        raw_from_cache = demo_build.collect_from_cache(cache)
        with tempfile.TemporaryDirectory() as tmp, patch("build.collect_live", return_value=raw_from_cache):
            out_live = Path(tmp) / "live-out"
            saved_cache = Path(tmp) / "saved-cache"
            out_reused = Path(tmp) / "reused-out"
            demo_build.build(out_live, save_cache=saved_cache)
            self.assertTrue((saved_cache / "paper/COMPLETE").is_file())
            for logical_name, _ in demo_build.CACHE_ARTIFACT_SPECS:
                self.assertTrue((saved_cache / logical_name).is_file(), f"missing {logical_name} in saved cache")
            demo_build.build(out_reused, from_cache=saved_cache)
            self.assertEqual((out_live / "index.html").read_bytes(), (out_reused / "index.html").read_bytes())
            self.assertEqual((out_reused / "index.html").read_bytes(), (DEMO_DIR / "index.html").read_bytes())

    def test_modified_simulator_fingerprint_refuses_reuse_modes(self) -> None:
        cache = self._require_cache()
        stale_fp = "0" * 64
        with tempfile.TemporaryDirectory() as tmp, patch("build.compute_simulator_fingerprint", return_value=stale_fp):
            with patch("build.run_command") as run_cmd:
                with self.assertRaisesRegex(ValueError, "simulator_fingerprint mismatch.*run live"):
                    demo_build.build(Path(tmp) / "out-cache", from_cache=cache)
                with self.assertRaisesRegex(ValueError, "simulator_fingerprint mismatch.*run live"):
                    demo_build.build(Path(tmp) / "out-paper", paper_dir=cache / "paper")
                run_cmd.assert_not_called()

    def test_tampered_pooled_csv_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"paper/pooled.csv"})
            pooled_path = tampered / "paper/pooled.csv"
            original = pooled_path.read_text(encoding="utf-8")
            self.assertIn("0.44722222222222224", original)
            pooled_path.write_text(original.replace("0.44722222222222224", "1.234567", 1), encoding="utf-8")
            # Layer 1 reconciler rejects directly
            with self.assertRaisesRegex(ValueError, "pooled\\.csv.*goodput_per_s"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)
            # Layer 2 manifest rejects --from-cache immediately
            with self.assertRaisesRegex(ValueError, "paper.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-tampered", from_cache=tampered)
            # Even 1e-9 drift must fail Layer 1 reconciliation
            pooled_path.write_text(
                original.replace("0.44722222222222224", f"{0.44722222222222224 + 1e-9:.17g}", 1),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "pooled\\.csv.*goodput_per_s"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)

    def test_tampered_crossover_csv_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"paper/crossover.csv"})
            cx_path = tampered / "paper/crossover.csv"
            original = cx_path.read_text(encoding="utf-8")
            cx_path.write_text(original.replace("30000000,wait", "30000001,wait", 1), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "crossover\\.csv.*disagree"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)
            with self.assertRaisesRegex(ValueError, "paper.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-cx", from_cache=tampered)

    def test_tampered_overlap_forced_json_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"overlap-forced.json"})
            of_path = tampered / "overlap-forced.json"
            doc = json.loads(of_path.read_text(encoding="utf-8"))
            doc["cells"][0]["comparison"]["fastest_ttft_ns"] += 1
            bad_text = json.dumps(doc)
            of_path.write_text(bad_text, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "overlap-forced\\.json disagrees"):
                demo_build.parse_overlap_source(
                    (cache / "overlap-source-forced.json").read_text(encoding="utf-8"),
                    (cache / "overlap-source-paired.json").read_text(encoding="utf-8"),
                    bad_text,
                    root=ROOT,
                )
            with self.assertRaisesRegex(ValueError, "overlap-forced\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-of", from_cache=tampered)

    def test_tampered_windows_p95_ttft_ns_plus_1ns_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"paper/windows.csv"})
            win_path = tampered / "paper/windows.csv"
            with win_path.open(newline="", encoding="utf-8") as f:
                reader = csv.DictReader(f)
                fieldnames = list(reader.fieldnames or [])
                rows = list(reader)
            rows[0]["p95_ttft_ns"] = str(int(rows[0]["p95_ttft_ns"]) + 1)
            with win_path.open("w", newline="", encoding="utf-8") as f:
                writer = csv.DictWriter(f, fieldnames=fieldnames, lineterminator="\n")
                writer.writeheader()
                writer.writerows(rows)
            # Layer 1 recomputes exact nearest-rank p95_ttft_ns from raw ledgers
            with self.assertRaisesRegex(ValueError, "windows\\.csv.*p95_ttft_ns"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)
            # Layer 2 rejects tampered cache immediately
            with self.assertRaisesRegex(ValueError, "paper.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-p95", from_cache=tampered)

    def test_tampered_windows_run_bytes_plus_64mib_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"paper/windows.csv"})
            win_path = tampered / "paper/windows.csv"
            with win_path.open(newline="", encoding="utf-8") as f:
                reader = csv.DictReader(f)
                fieldnames = list(reader.fieldnames or [])
                rows = list(reader)

            # Case A: +64 MiB added to nominal row only -> caught by Layer 1 AND Layer 2
            nom_idx = next(i for i, r in enumerate(rows) if r["policy"] == "nominal" and int(r["run_bytes"]) > 0)
            orig_bytes = int(rows[nom_idx]["run_bytes"])
            rows[nom_idx]["run_bytes"] = str(orig_bytes + demo_build.BLOCK_BYTES)
            with win_path.open("w", newline="", encoding="utf-8") as f:
                writer = csv.DictWriter(f, fieldnames=fieldnames, lineterminator="\n")
                writer.writeheader()
                writer.writerows(rows)
            with self.assertRaisesRegex(ValueError, "windows\\.csv.*run_bytes"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)

            # Case B: +64 MiB added to BOTH nominal and aware rows -> Layer 2 rejects --paper-dir before Cargo
            aw_idx = next(
                i
                for i, r in enumerate(rows)
                if r["trace"] == rows[nom_idx]["trace"]
                and r["load"] == rows[nom_idx]["load"]
                and r["window_start_ms"] == rows[nom_idx]["window_start_ms"]
                and r["policy"] == "aware"
            )
            rows[aw_idx]["run_bytes"] = str(int(rows[aw_idx]["run_bytes"]) + demo_build.BLOCK_BYTES)
            with win_path.open("w", newline="", encoding="utf-8") as f:
                writer = csv.DictWriter(f, fieldnames=fieldnames, lineterminator="\n")
                writer.writeheader()
                writer.writerows(rows)
            with patch("build.run_command") as run_cmd:
                with self.assertRaisesRegex(ValueError, "--paper-dir refused.*paper.*SHA-256 mismatch.*run live"):
                    demo_build.build(Path(tmp) / "out-paper-rb", paper_dir=tampered / "paper")
                run_cmd.assert_not_called()
            with self.assertRaisesRegex(ValueError, "paper.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-cache-rb", from_cache=tampered)

    def test_tampered_primary_ledger_emitted_tokens_500_to_501_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            ledger_rel = "paper/conversation-1-30000-nominal.csv"
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {ledger_rel})
            ledger_path = tampered / ledger_rel
            with ledger_path.open(newline="", encoding="utf-8") as f:
                reader = csv.DictReader(f)
                fieldnames = list(reader.fieldnames or [])
                rows = list(reader)
            target_row = next(r for r in rows if r["status"] == "completed" and r["emitted_tokens"] == "500")
            target_row["emitted_tokens"] = "501"
            with ledger_path.open("w", newline="", encoding="utf-8") as f:
                writer = csv.DictWriter(f, fieldnames=fieldnames, lineterminator="\n")
                writer.writeheader()
                writer.writerows(rows)
            # Layer 1 checks emitted_tokens against exact Mooncake source output_length
            with self.assertRaisesRegex(ValueError, "emitted_tokens 501 outside"):
                demo_build.parse_primary(tampered / "paper", self.paper_cfg, self.arrivals_by_trace)
            # Layer 2 rejects tampered cache immediately
            with self.assertRaisesRegex(ValueError, "paper.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-emitted", from_cache=tampered)

    def test_tampered_placement_regret_on_time_flag_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"placement-regret.json"})
            pr_path = tampered / "placement-regret.json"
            doc = json.loads(pr_path.read_text(encoding="utf-8"))
            br = doc["samples"][0]["case"]["branches"][0]
            self.assertTrue(br["evaluation"]["on_time"])
            br["evaluation"]["on_time"] = False
            bad_text = json.dumps(doc)
            pr_path.write_text(bad_text, encoding="utf-8")
            # Layer 1 recomputes on_time directly from status, TTFT, and TPOT
            with self.assertRaisesRegex(ValueError, "placement-regret.*on_time flag"):
                demo_build.parse_placement_regret(bad_text, self.arrivals_by_trace)
            # Layer 2 rejects tampered cache immediately
            with self.assertRaisesRegex(ValueError, "placement-regret\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-regret", from_cache=tampered)

    def test_tampered_designed_routed_bytes_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"designed.json"})
            des_path = tampered / "designed.json"
            doc = json.loads(des_path.read_text(encoding="utf-8"))
            doc["runs"][0]["routed_delivered_bytes"] += demo_build.BLOCK_BYTES
            bad_text = json.dumps(doc)
            des_path.write_text(bad_text, encoding="utf-8")
            # Layer 1 checks physical receipt block counts against routed_delivered_bytes
            with self.assertRaisesRegex(ValueError, "designed.*physical receipt bytes.*disagree"):
                demo_build.parse_designed(bad_text)
            # Layer 2 rejects tampered cache immediately
            with self.assertRaisesRegex(ValueError, "designed\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-designed", from_cache=tampered)

    def test_tampered_overlap_source_busy_end_ns_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"overlap-source-forced.json"})
            osf_path = tampered / "overlap-source-forced.json"
            doc = json.loads(osf_path.read_text(encoding="utf-8"))
            doc["cells"][0]["source_busy_end_ns"] += 1
            bad_text = json.dumps(doc)
            osf_path.write_text(bad_text, encoding="utf-8")
            # Layer 1 checks source_busy_end_ns against pinned overlap-source-v1.toml levels
            with self.assertRaisesRegex(ValueError, "source_busy_end_ns.*disagrees with pinned"):
                demo_build.parse_overlap_source(
                    bad_text,
                    (cache / "overlap-source-paired.json").read_text(encoding="utf-8"),
                    (cache / "overlap-forced.json").read_text(encoding="utf-8"),
                    root=ROOT,
                )
            # Layer 2 rejects tampered cache immediately
            with self.assertRaisesRegex(ValueError, "overlap-source-forced\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-osf", from_cache=tampered)

    def test_tampered_overlap_source_paired_forecast_rejected(self) -> None:
        cache = self._require_cache()
        forced_text = (cache / "overlap-source-forced.json").read_text(encoding="utf-8")
        overlap_forced_text = (cache / "overlap-forced.json").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"overlap-source-paired.json"})
            osp_path = tampered / "overlap-source-paired.json"
            doc = json.loads(osp_path.read_text(encoding="utf-8"))
            # Case A: alter probe_alternatives forecast on shared placement A/12
            doc["cells"][0]["probe_alternatives"][0]["budgeted_predicted_ttft_ns"] += 1
            bad_text_a = json.dumps(doc)
            osp_path.write_text(bad_text_a, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "probe_alternatives forecast.*disagrees"):
                demo_build.parse_overlap_source(forced_text, bad_text_a, overlap_forced_text, root=ROOT)
            with self.assertRaisesRegex(ValueError, "overlap-source-paired\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-osp", from_cache=tampered)

            # Case B: alter BOTH probe_alternatives AND budgeted arm forecast score on shared placement A/12
            cell0 = doc["cells"][0]
            probe_dec_idx = next(
                idx for idx, d in enumerate(cell0["replay"]["budgeted"]["run"]["decisions"]) if d["id"] == cell0["probe_id"]
            )
            for s in cell0["replay"]["budgeted"]["forecasts"][probe_dec_idx]["scores"]:
                if s["worker"] == "A" and s["total_prefix_blocks"] == 12:
                    s["predicted_ttft_ns"] += 1
            for m in cell0["replay"]["measured"]:
                if m["id"] == cell0["probe_id"]:
                    m["budgeted"]["predicted_ttft_ns"] += 1
            bad_text_b = json.dumps(doc)
            with self.assertRaisesRegex(ValueError, "longest_predicted_ttft_ns.*disagrees with budgeted_predicted_ttft_ns"):
                demo_build.parse_overlap_source(forced_text, bad_text_b, overlap_forced_text, root=ROOT)

    def test_tampered_cache_lf_to_cr_one_byte_change_rejected(self) -> None:
        cache = self._require_cache()
        with tempfile.TemporaryDirectory() as tmp:
            tampered = Path(tmp) / "cache"
            self._mirror_cache(cache, tampered, {"placement-regret.json"})
            reg_path = tampered / "placement-regret.json"
            raw_bytes = reg_path.read_bytes()
            self.assertTrue(raw_bytes.endswith(b"\n"))
            reg_path.write_bytes(raw_bytes[:-1] + b"\r")
            with self.assertRaisesRegex(ValueError, "placement-regret\\.json.*SHA-256 mismatch.*run live"):
                demo_build.build(Path(tmp) / "out-cr", from_cache=tampered)


if __name__ == "__main__":
    unittest.main()
