"""Manual artifact measurement must never enter the publication graph."""

import unittest
from pathlib import Path

import yaml


class FoundationWorkflowTests(unittest.TestCase):
    def test_only_manual_dispatch_can_run_foundation_measurement(self):
        workflow = yaml.safe_load(
            (Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml").read_text()
        )
        job = workflow["jobs"]["foundation-cohort-comparison"]
        self.assertEqual(
            job["if"],
            "github.event_name == 'workflow_dispatch' && inputs['foundation-cohort-comparison'] "
            "&& !inputs['foundation-upgrade-comparison'] && !inputs['foundation-current-comparison'] "
            "&& !inputs['foundation-phase-attribution'] && !inputs['foundation-floor-attribution']",
        )
        self.assertEqual(job["permissions"], {"contents": "read", "actions": "read"})
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        text = str(job)
        self.assertNotIn("uv build", text)
        self.assertNotIn("uv publish", text)
        self.assertNotIn("cargo build", text)
        self.assertIn("scripts/foundation_cohort.py", text)
        self.assertIn("python -B scripts/foundation_cohort.py", text)
        uploads = [step for step in job["steps"] if "upload-artifact" in step.get("uses", "")]
        self.assertEqual(len(uploads), 1)
        self.assertIs(uploads[0]["with"].get("include-hidden-files"), True)

    def test_manual_foundation_selection_excludes_release_and_historical_controller(self):
        workflow = yaml.safe_load(
            (Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml").read_text()
        )
        for name in ("plan", "approve-release", "prepare"):
            condition = workflow["jobs"][name]["if"]
            self.assertIn("!inputs['foundation-cohort-comparison']", condition)
            self.assertIn("!inputs['inference-comparison']", condition)
        self.assertIn(
            "!inputs['foundation-cohort-comparison']",
            workflow["jobs"]["inference-comparison"]["if"],
        )


if __name__ == "__main__":
    unittest.main()
