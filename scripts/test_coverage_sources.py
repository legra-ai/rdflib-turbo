"""The check of native-coverage-sources.json, in a repository of its own."""

import json
import os
import subprocess
import tempfile
import unittest
from hashlib import sha256
from pathlib import Path

from check_coverage_sources import INVENTORY, check

LISTED = "src/store/mod.rs"


class CoverageSourcesTests(unittest.TestCase):
    def setUp(self):
        # A commit hook sets variables such as GIT_INDEX_FILE for the outer repository.
        self.variables = {name: os.environ.pop(name) for name in list(os.environ) if "GIT_" in name}
        self.addCleanup(os.environ.update, self.variables)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write(LISTED, "mod a;\n")
        self.list_file(LISTED)
        self.git("init", "-q")
        self.git("add", ".")
        self.git(
            *("-c", "user.name=test", "-c", "user.email=test@example.org"),
            *("-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"),
            *("commit", "-qm", "start"),
        )

    def git(self, *arguments):
        subprocess.run(["git", *arguments], cwd=self.root, check=True)

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def list_file(self, name):
        digest = sha256((self.root / name).read_bytes()).hexdigest()
        self.write(INVENTORY, json.dumps({name: {"sha256": digest, "reason": "test"}}))

    def test_a_right_list_passes(self):
        self.assertEqual(check(self.root), [])
        self.assertEqual(check(self.root, staged=True), [])

    def test_a_changed_file_fails_and_the_message_has_the_new_hash(self):
        self.write(LISTED, "mod a;\nmod b;\n")
        [problem] = check(self.root)
        self.assertIn(sha256(b"mod a;\nmod b;\n").hexdigest(), problem)

    def test_a_missing_file_fails(self):
        (self.root / LISTED).unlink()
        [problem] = check(self.root)
        self.assertIn("the file is gone", problem)

    def test_an_entry_that_is_no_source_file_of_ours_fails(self):
        self.write("vendor/other/src/lib.rs", "")
        self.list_file("vendor/other/src/lib.rs")
        [problem] = check(self.root)
        self.assertIn("not one of our source files", problem)

    def test_a_new_file_needs_no_entry(self):
        self.write("src/store/new.rs", "fn new() {}\n")
        self.assertEqual(check(self.root), [])

    def test_a_commit_is_checked_by_what_is_staged(self):
        self.write(LISTED, "mod a;\nmod b;\n")
        self.assertEqual(check(self.root, staged=True), [])
        self.git("add", LISTED)
        self.assertEqual(len(check(self.root, staged=True)), 1)
        self.list_file(LISTED)
        self.assertEqual(len(check(self.root, staged=True)), 1)
        self.git("add", INVENTORY)
        self.write(LISTED, "mod c;\n")
        self.assertEqual(check(self.root, staged=True), [])

    def test_a_staged_removal_fails(self):
        self.git("rm", "-q", LISTED)
        self.assertEqual(len(check(self.root, staged=True)), 1)


if __name__ == "__main__":
    unittest.main()
