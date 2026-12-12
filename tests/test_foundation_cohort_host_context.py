"""Retain host conditions without altering benchmark admission or host settings."""

import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_host import snapshot


class HostContextTests(unittest.TestCase):
    def test_linux_retains_affinity_load_and_frequency_policy(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            policy = root / "devices/system/cpu/cpufreq/policy0"
            policy.mkdir(parents=True)
            (policy / "scaling_governor").write_text("performance\n")
            (policy / "scaling_cur_freq").write_text("3200000\n")
            with (
                patch("foundation_cohort_host.platform.system", return_value="Linux"),
                patch(
                    "foundation_cohort_host.os.sched_getaffinity", return_value={3, 1}, create=True
                ),
                patch("foundation_cohort_host.os.getloadavg", return_value=(0.1, 0.2, 0.3)),
            ):
                result = snapshot(root)
            self.assertEqual(result["affinity"], [1, 3])
            self.assertEqual(result["load_average"], [0.1, 0.2, 0.3])
            self.assertEqual(
                result["frequency_policies"],
                [{"policy": "policy0", "governor": "performance", "current_khz": 3200000}],
            )
            self.assertIn("voluntary_context_switches", result["process"])
            self.assertIn("monotonic_ns", result)
            self.assertEqual((policy / "scaling_governor").read_text(), "performance\n")

    def test_missing_frequency_interface_is_explicit(self):
        with tempfile.TemporaryDirectory() as folder:
            with (
                patch("foundation_cohort_host.platform.system", return_value="Linux"),
                patch("foundation_cohort_host.os.sched_getaffinity", return_value={0}, create=True),
            ):
                result = snapshot(Path(folder))
            self.assertEqual(result["frequency_policies"], [])
            self.assertEqual(result["frequency_status"], "not-exposed")

    def test_malformed_exposed_frequency_fails_instead_of_hiding_it(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            policy = root / "devices/system/cpu/cpufreq/policy0"
            policy.mkdir(parents=True)
            (policy / "scaling_governor").write_text("performance\n")
            (policy / "scaling_cur_freq").write_text("invalid\n")
            with patch("foundation_cohort_host.platform.system", return_value="Linux"):
                with self.assertRaises(ValueError):
                    snapshot(root)

    def test_macos_does_not_claim_linux_affinity_or_frequency(self):
        with patch("foundation_cohort_host.platform.system", return_value="Darwin"):
            result = snapshot()
        self.assertIsNone(result["affinity"])
        self.assertEqual(result["frequency_status"], "not-collected-on-Darwin")


if __name__ == "__main__":
    unittest.main()
