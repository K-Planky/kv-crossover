"""Edge cases absent from the all-tied v1 policy comparison."""
import unittest

from experiments.replication import NS_PER_MS, calibration, cohort, normalize


class ReplicationTests(unittest.TestCase):
    def test_absolute_times_and_targets(self):
        start = 300_000
        expected = {10: (start, 1), 11: (start, 3), 12: (start, 4), 13: (start, 1)}

        def row(first_ms, last_ms, emitted, status="completed"):
            return dict(arrival_ns=0, first_ns=first_ms * NS_PER_MS if emitted else None,
                        last_ns=last_ms * NS_PER_MS if emitted else None, emitted=emitted,
                        status=status, placement=None if status == "rejected" else ["A", {}])

        rows = normalize({"ledger": [
            (10, row(1000, 1000, 1)),  # Inclusive TTFT, no TPOT target.
            (11, row(100, 300, 3)),    # Inclusive TPOT: exactly 100 ms/gap.
            (12, row(100, 302, 3, "decode_capacity_failure")),
            (13, row(0, 0, 0, "rejected")),
        ]}, expected, start)
        self.assertEqual([i for i in rows if rows[i]["on_time"]], [10, 11])
        self.assertEqual(rows[10]["first_ns"], 301_000 * NS_PER_MS)
        self.assertEqual(rows[12]["last_ns"], 300_302 * NS_PER_MS)
        self.assertTrue(rows[12]["miss_tpot"])
        self.assertTrue(rows[13]["miss_ttft"])
        with self.assertRaisesRegex(ValueError, "ledger IDs"):
            normalize({"ledger": [(11, row(100, 300, 3))]}, expected, start)

    def test_pairing_counts_gains_and_losses_separately(self):
        ids = [10, 11, 12]

        def ledger(good):
            return {i: dict(on_time=i in good, miss_ttft=i not in good, miss_tpot=False,
                            status="completed", ttft=1) for i in ids}

        flags = {i: dict(remote_plan=i != 12, contested=i == 10, exposed=i == 10,
                         flip=i == 10, nominal={"predicted_ttft_ns": 1}) for i in ids}
        row, gained, lost, _ = cohort(ids, ledger({10}), ledger({11, 12}), flags, 60)
        self.assertEqual((gained, lost), ([11, 12], [10]))
        self.assertEqual(row["delta_goodput_rps"], 1 / 60)
        self.assertEqual(row["contested_fraction"], 1 / 3)
        empty, *_ = cohort([], {}, {}, {}, 60)
        self.assertEqual(empty["offered"], 0)
        self.assertEqual(empty["delta_goodput_rps"], 0)
        self.assertIsNone(empty["contested_fraction"])
        self.assertIsNone(empty["median_signed_error_ms"])

    def test_signed_calibration_keeps_missing_separate_and_excludes_exact_ties_from_high(self):
        m = NS_PER_MS
        stats = calibration([(m, 3 * m), (m, m), (2 * m, m), (None, None)])
        self.assertEqual((stats["with_first_token"], stats["without_first_token"]), (3, 1))
        self.assertEqual(stats["median_signed_error_ms"], 0)
        self.assertEqual(stats["overpredicted_fraction"], 1 / 3)


if __name__ == "__main__":
    unittest.main()
