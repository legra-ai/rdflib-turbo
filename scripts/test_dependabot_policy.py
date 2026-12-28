"""Dependabot merges must use the dedicated App without release authority."""

import unittest
from pathlib import Path


class DependabotPolicyTests(unittest.TestCase):
    def test_no_second_dependabot_merger(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        self.assertFalse(
            (workflows / "dependabot-auto-merge.yml").exists(),
            "Dependabot must have exactly one tested-head merger",
        )

    def test_dedicated_merge_identity(self):
        root = Path(__file__).resolve().parents[1]
        path = root / ".github/workflows/dependabot-merge.yml"
        self.assertTrue(path.exists(), "A trusted completed-CI handler is required")
        workflow = path.read_text()
        self.assertNotIn("secrets.RELEASE_WRITER_APP_", workflow)
        self.assertIn("app-id: ${{ secrets.RELEASE_MERGER_APP_ID }}", workflow)
        self.assertIn("private-key: ${{ secrets.RELEASE_MERGER_APP_KEY }}", workflow)
        action = workflow.split("merge-tested-dependabot@", 1)[1]
        self.assertIn("app-id: ${{ secrets.RELEASE_MERGER_APP_ID }}", action)
        self.assertIn("workflow_run:", workflow)
        self.assertNotIn("pull_request_target:", workflow)

    def test_own_crates_do_not_wait_and_stay_together(self):
        """Both lists of our own crates are the same, and no update-types limit them.

        Dependabot counts every 0.0.x version of a crate as a major update.
        """
        root = Path(__file__).resolve().parents[1]
        cargo = (root / ".github/dependabot.yml").read_text().split("- package-ecosystem:")[1]
        cooldown, groups = cargo.split("cooldown:")[1].split("groups:")
        own = groups.split("own-crates:")[1].split("compatible:")[0]
        self.assertNotIn("update-types", own)

        def names(lines):
            return [line.strip() for line in lines.splitlines() if line.strip().startswith("- ")]

        excluded = names(cooldown)
        self.assertIn("- rdf-xml-codec", excluded)
        self.assertEqual(excluded, names(own))


if __name__ == "__main__":
    unittest.main()
