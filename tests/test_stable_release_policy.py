"""Publication versions use three numeric components and automatic patch increments."""

import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class StableReleasePolicyTests(unittest.TestCase):
    def test_coverage_allows_compatible_companion_updates(self):
        project = tomllib.loads((ROOT / "pyproject.toml").read_text())
        for name in ("pyshacl-turbo", "owlrl-turbo"):
            requirement = next(
                item for item in project["dependency-groups"]["coverage"] if item.startswith(name)
            )
            self.assertIn(">=", requirement)
            self.assertNotIn("==", requirement)

    def version(self):
        return tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["version"]

    def test_next_publication_has_a_stable_three_component_version(self):
        self.assertRegex(self.version(), r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")

    def test_release_plan_and_preparation_both_use_patch_increments(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertEqual(re.findall(r"release-bump: (\w+)", workflow), ["patch", "patch"])

    def test_lock_matches_the_project_version(self):
        lock = tomllib.loads((ROOT / "uv.lock").read_text())
        package = next(p for p in lock["package"] if p["name"] == "rdflib-turbo")
        self.assertEqual(package["version"], self.version())

    def test_cargo_and_python_release_versions_match(self):
        cargo = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
        self.assertEqual(cargo, self.version())


if __name__ == "__main__":
    unittest.main()
