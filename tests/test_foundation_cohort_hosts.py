"""Each measurement host must select its own exact original artifact and target."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_artifacts import host_configuration


class FoundationHostTests(unittest.TestCase):
    def test_original_linux_and_macos_profiles_are_explicit(self):
        linux = host_configuration("Linux", "x86_64")
        mac = host_configuration("Darwin", "arm64")
        self.assertEqual(linux["target"], "x86_64-unknown-linux-gnu")
        self.assertEqual(mac["target"], "aarch64-apple-darwin")
        self.assertEqual(linux["artifact"], "release-wheel-x86_64-unknown-linux-gnu")
        self.assertEqual(mac["artifact"], "release-wheel-aarch64-apple-darwin")
        self.assertEqual(linux["wheel_tag"], "manylinux_2_28_x86_64")
        self.assertEqual(mac["wheel_tag"], "macosx_11_0_arm64")

    def test_unknown_hosts_cannot_fall_back_to_another_platform(self):
        for system, machine in (("Windows", "AMD64"), ("Linux", "aarch64"), ("Darwin", "x86_64")):
            with self.assertRaises(ValueError):
                host_configuration(system, machine)


if __name__ == "__main__":
    unittest.main()
