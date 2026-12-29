"""Untested wheels stay out of a release, and are the same files as the tested ones."""

import contextlib
import io
import re
import tempfile
import unittest
from fnmatch import fnmatchcase
from pathlib import Path

import wheel_hashes

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"


def steps(job):
    return re.split(r"\n      - ", job)[1:]


def value(step, key, indent=8):
    found = re.search(rf"^ {{{indent}}}{key}: (.+)$", step, re.MULTILINE)
    return found and re.sub(r"^(['\"])(.*)\1$", r"\2", found[1])


def argument(step, key):
    """A value under `with`, not the name of the step itself."""
    return value(step, key, indent=10)


class UntestedWheelTests(unittest.TestCase):
    def setUp(self):
        self.workflow = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        job = self.workflow.split("\n  wheels:\n", 1)[1]
        self.steps = steps(re.split(r"\n  [\w-]+:\n", job)[0])
        self.tests = self.only(lambda step: "scripts/test_wheel.py" in step)
        self.build = max(i for i, step in enumerate(self.steps) if "name: Build native" in step)
        uploads = [i for i, step in enumerate(self.steps) if "actions/upload-artifact@" in step]
        self.untested, self.tested = uploads

    def only(self, wanted):
        [index] = [i for i, step in enumerate(self.steps) if wanted(step)]
        return index

    def test_a_release_takes_only_what_is_uploaded_after_the_tests(self):
        self.assertLess(self.tests, self.tested)
        self.assertEqual(argument(self.steps[self.tested], "name"), "${{ matrix.artifact }}")
        name = argument(self.steps[self.untested], "name")
        self.assertEqual(name, "untested-wheel-${{ matrix.target }}")
        taken = []
        for path in WORKFLOWS.glob("*.yml"):
            for step in steps(path.read_text(encoding="utf-8")):
                if "actions/download-artifact@" in step:
                    taken.append(argument(step, "pattern") or argument(step, "name"))
        self.assertIn("release-*", taken)
        for pattern in taken:
            self.assertIsNotNone(pattern, "a download without a name or pattern takes everything")
            self.assertFalse(fnmatchcase(name, pattern), pattern)
        for job in ("test", "publish"):
            text = re.split(r"\n  [\w-]+:\n", self.workflow.split(f"\n  {job}:\n", 1)[1])[0]
            [download] = [step for step in steps(text) if "actions/download-artifact@" in step]
            self.assertEqual(argument(download, "pattern"), "release-*")

    def test_the_untested_wheel_exists_for_a_short_time_and_only_in_pull_requests(self):
        self.assertLess(self.build, self.untested)
        self.assertLess(self.untested, self.tests)
        self.assertEqual(argument(self.steps[self.untested], "retention-days"), "3")
        # The name exists already when a failed job runs again.
        self.assertEqual(argument(self.steps[self.untested], "overwrite"), "true")
        before = self.only(lambda step: "wheel_hashes.py untested" in step)
        after = self.only(lambda step: "wheel_hashes.py tested" in step)
        self.assertEqual(before + 1, self.untested)
        self.assertLess(self.tests, after)
        self.assertLess(after, self.tested)
        for index in (before, self.untested, after):
            self.assertEqual(value(self.steps[index], "if"), "github.event_name == 'pull_request'")


class HashTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dist, self.record = Path(folder.name, "dist"), Path(folder.name, "hashes.txt")
        self.dist.mkdir()
        self.wheel = self.dist / "a-1-py3-none-any.whl"
        self.wheel.write_bytes(b"wheel")

    def run_step(self, step):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            wheel_hashes.main([step, str(self.record), "--directory", str(self.dist)])
        return output.getvalue().splitlines()

    def test_both_steps_print_the_same_hash(self):
        before, after = self.run_step("untested"), self.run_step("tested")
        self.assertEqual(before[0], "SHA-256 of the untested wheel:")
        self.assertRegex(before[1], r"^[0-9a-f]{64}  a-1-py3-none-any\.whl$")
        self.assertEqual(before[1:], after[1:])

    def test_another_file_fails(self):
        self.run_step("untested")
        self.wheel.write_bytes(b"another wheel")
        with self.assertRaises(SystemExit):
            self.run_step("tested")

    def test_an_additional_or_missing_wheel_fails(self):
        self.run_step("untested")
        (self.dist / "b-1-py3-none-any.whl").write_bytes(b"wheel")
        with self.assertRaises(SystemExit):
            self.run_step("tested")
        for wheel in self.dist.iterdir():
            wheel.unlink()
        with self.assertRaises(SystemExit):
            self.run_step("untested")


if __name__ == "__main__":
    unittest.main()
