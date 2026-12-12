"""Retain host conditions without altering benchmark admission or host settings."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort import compare
from foundation_cohort_host import snapshot


class HostContextTests(unittest.TestCase):
    def setUp(self):
        usage = {
            "user_seconds": 1.0,
            "system_seconds": 0.5,
            "voluntary_context_switches": 3,
            "involuntary_context_switches": 2,
        }
        for patcher in (
            patch("foundation_cohort_host.process_usage", return_value=usage),
            patch(
                "foundation_cohort_host.os.getloadavg", return_value=(0.0, 0.0, 0.0), create=True
            ),
        ):
            patcher.start()
            self.addCleanup(patcher.stop)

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

    def test_setup_failure_retains_context_and_failed_request(self):
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / "experiment"
            with (
                patch("foundation_cohort.require_parent_interpreter"),
                patch("foundation_cohort.host_configuration", return_value={}),
                patch("foundation_cohort.snapshot", side_effect=[{"point": 1}, {"point": 2}]),
                patch("foundation_cohort.prepare", side_effect=RuntimeError("input failure")),
                patch.dict("os.environ"),
            ):
                with self.assertRaisesRegex(RuntimeError, "input failure"):
                    compare(output)
            start = json.loads((output / "authority/host-start.json").read_text())
            end = json.loads((output / "authority/host-end.json").read_text())
            request = json.loads((output / "request.json").read_text())
            self.assertEqual((start, end), ({"point": 1}, {"point": 2}))
            self.assertEqual(request["status"], "NOT_PASSED")
            self.assertIn("input failure", request["error"])


if __name__ == "__main__":
    unittest.main()
