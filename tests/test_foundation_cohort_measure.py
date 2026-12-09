"""Missing rows, discarded samples and failed guards cannot establish acceptance."""

import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_measure import REQUIRED_CASES, acceptance
from inference_comparison import ARMS


class FoundationMeasurementTests(unittest.TestCase):
    def rows(self):
        return [
            {
                "case": case,
                "arm": arm,
                "guard": None,
                "records": [
                    {
                        "stage": "measured",
                        "oracle": True,
                        "cpu_ns": 100,
                        "wall_ns": 100,
                        "peak_bytes": 100,
                    }
                ],
            }
            for case in REQUIRED_CASES
            for arm in ARMS
        ]

    def test_complete_pair_passes_without_relaxing_existing_budget(self):
        self.assertEqual(acceptance(self.rows())["status"], "PASS")

    def test_every_required_row_and_sample_is_mandatory(self):
        for index in range(len(self.rows())):
            rows = self.rows()
            del rows[index]
            self.assertEqual(acceptance(rows)["status"], "NOT_PASSED")

    def test_duplicate_outlier_guard_and_oracle_failure_are_not_discarded(self):
        original = self.rows()
        mutations = [
            lambda rows: rows.append(copy.deepcopy(rows[0])),
            lambda rows: rows[0].update(guard="90second wall guard"),
            lambda rows: rows[0]["records"][0].update(oracle=False),
            lambda rows: rows[0]["records"][0].update(cpu_ns=1000),
            lambda rows: [
                row["records"][0].update(peak_bytes=106) for row in rows if row["arm"] == "head"
            ],
            lambda rows: rows[0].update(case="unregistered-row"),
        ]
        for mutate in mutations:
            rows = copy.deepcopy(original)
            mutate(rows)
            self.assertEqual(acceptance(rows)["status"], "NOT_PASSED")


if __name__ == "__main__":
    unittest.main()
