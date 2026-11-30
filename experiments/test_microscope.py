import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from microscope import build, hand_branches, result

HAND = """prefix_blocks,ttft_ns,delivered_bytes,neighbor_2_offset_ns
0,90000000,0,40000000
1,80000000,67108864,40000000
2,70000000,134217728,40000000
3,80000000,201326592,40000000
4,90000000,268435456,40000000
"""
SCORES = """link_forecast,menu,worker,total_prefix_blocks,new_copy_bytes,joined_remaining_bytes,predicted_backlog_ns,predicted_blocks_ready_ns,predicted_ttft_ns
""" + "".join(
    f"{f},budgeted,B,{k},{k * 67108864},0,41000000,{k * 20000000},{ms * 1000000}\n"
    for f in ("nominal", "aware") for k, ms in enumerate((91, 81, 71, 80, 90))
)


class MicroscopeTests(unittest.TestCase):
    def test_display_separates_forecast_actual_and_physical_units(self):
        branches = hand_branches(HAND, SCORES)
        fastest = min(branches, key=lambda b: b.actual_ttft_ns)
        self.assertEqual(fastest.key, "hand-B-2")
        html = result(fastest)
        self.assertIn('id="hand-B-2" hidden', html)
        self.assertIn("71.000 / 71.000 ms", html)
        self.assertIn("70.000 ms", html)
        self.assertIn("128 MiB new", html)
        self.assertIn("ID 2: only token at +40.000 ms", html)

    def test_missing_measurement_is_not_a_selectable_cut(self):
        with self.assertRaisesRegex(ValueError, "one measured row"):
            hand_branches(HAND.replace("2,70000000,134217728,40000000\n", ""), SCORES)

    def test_wrong_neighbor_tick_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "forced work disagrees"):
            hand_branches(HAND.replace("70000000,134217728,40000000", "70000000,134217728,40000001"), SCORES)

    def test_replay_failure_does_not_publish(self):
        failure = subprocess.CalledProcessError(1, "inspect")
        with tempfile.TemporaryDirectory() as tmp, patch(
            "microscope.command", side_effect=["head\n", "", HAND, SCORES, failure],
        ):
            out = Path(tmp) / "microscope"
            with self.assertRaises(subprocess.CalledProcessError):
                build(out)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_output_collision_does_not_replace_previous_evidence(self):
        with tempfile.TemporaryDirectory() as tmp, patch("microscope.command") as command:
            out = Path(tmp) / "microscope"
            out.mkdir()
            (out / "index.html").write_text("previous exhibit")
            with self.assertRaisesRegex(ValueError, "output already exists"):
                build(out)
            self.assertEqual((out / "index.html").read_text(), "previous exhibit")
            command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
