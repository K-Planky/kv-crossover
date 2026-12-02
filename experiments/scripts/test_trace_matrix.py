"""Small independent trace-matrix arithmetic and boundary fixtures."""
import unittest

from trace_matrix import BLOCK_BYTES, NS_PER_MS, POLICIES, calibration_stats, compare, contrasts, receipt_bytes


class MatrixTests(unittest.TestCase):
    def test_interactions_are_unscaled_differences_of_paired_differences(self):
        # Arbitrary baseline + three main terms + three two-way terms + one three-way term.
        cells = {}
        for i, p in enumerate(POLICIES):
            a, b, c = i >> 2, (i >> 1) & 1, i & 1
            cells[p] = {"on_time": 30 + a + 2*b - 3*c + 4*a*b + 5*a*c - 6*b*c + 7*a*b*c}
        got = {(e["factors"], e["held_fixed"]): e["net_on_time"] for e, _ in contrasts(cells, 10)}
        self.assertEqual(len(got), 19)
        self.assertEqual(got["menu", "scheduler-aware / aware"], 17)
        self.assertEqual(got["link", "longest / scheduler-aware"], -9)
        self.assertEqual(got["menu × compute", "nominal"], 4)
        self.assertEqual(got["menu × compute", "aware"], 11)
        self.assertEqual(got["compute × link", "longest"], -6)
        self.assertEqual(got["menu × compute × link", ""], 7)

    def test_pair_keeps_gains_losses_and_missing_latency(self):
        ms = NS_PER_MS
        row = lambda good, ttft, tpot: dict(on_time=good, ttft=ttft, tpot=tpot)
        before = [row(True, ms, ms), row(False, None, None), row(False, None, None), row(True, 2*ms, None)]
        after = [row(False, None, None), row(True, ms, None), row(False, None, None), row(True, ms, None)]
        result = compare(before, after, 60, -BLOCK_BYTES)
        self.assertEqual((result["gained"], result["lost"], result["delta_goodput_rps"]), (1, 1, 0))
        self.assertEqual(result["paired_delta_ttft_median_ms"], -1)
        self.assertEqual(result["paired_delta_ttft_n"], 1)
        self.assertEqual(result["ttft_missing_before_only"], 1)
        self.assertEqual(result["ttft_missing_after_only"], 1)
        self.assertEqual(result["ttft_missing_both"], 1)
        self.assertIsNone(result["paired_delta_tpot_p95_ms"])

    def test_each_receipt_counts_once_in_half_open_intervals(self):
        ms = NS_PER_MS
        receipts = [10*ms-1, 10*ms, 20*ms-1, 20*ms, 20*ms, 30*ms]
        self.assertEqual(receipt_bytes(receipts, 10, 20), 2*BLOCK_BYTES)
        self.assertEqual(receipt_bytes(receipts, 20, 30), 2*BLOCK_BYTES)
        self.assertEqual(receipt_bytes(receipts, 10, 30), 4*BLOCK_BYTES)

    def test_calibration_counts_rejections_and_fallback_without_imputing(self):
        ms = NS_PER_MS
        ledger = {1: {"ttft": 10*ms}, 2: {"ttft": 5*ms}, 3: {"ttft": None}, 4: {"ttft": None}}
        score = lambda a, b, f: dict(serial_predicted_ttft_ns=a*ms, scheduler_predicted_ttft_ns=b*ms,
                                      scheduler_fell_back_to_serial=f)
        scores = {1: score(20, 10, False), 2: score(7, 7, True), 3: score(1, 1, True), 4: None}
        serial, projected = calibration_stats(ledger, scores, ledger)
        self.assertEqual(serial["median_signed_error_ms"], 6)
        self.assertEqual(projected["median_signed_error_ms"], 1)
        self.assertEqual(projected["absolute_error_p95_ms"], 2)
        self.assertEqual(projected["with_first_token"], 2)
        self.assertEqual(projected["without_first_token"], 2)
        self.assertEqual(projected["selected_without_first_token"], 1)
        self.assertEqual(projected["scheduler_fallback"], 2)
        self.assertEqual(projected["scheduler_fallback_with_token"], 1)


if __name__ == "__main__":
    unittest.main()
