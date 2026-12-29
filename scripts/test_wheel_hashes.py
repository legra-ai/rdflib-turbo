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
    """The built wheel travels from job to job; only a wheel that passed becomes release-*."""

    def setUp(self):
        self.workflow = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")

    def job(self, name):
        text = self.workflow.split(f"\n  {name}:\n", 1)[1]
        return re.split(r"\n  [\w-]+:\n", text)[0]

    def only(self, name, wanted):
        [index] = [i for i, step in enumerate(steps(self.job(name))) if wanted in step]
        return index, steps(self.job(name))[index]

    def uploads(self, name):
        return [
            (i, argument(step, "name"))
            for i, step in enumerate(steps(self.job(name)))
            if "actions/upload-artifact@" in step
        ]

    def test_the_build_job_offers_only_the_untested_wheel_and_its_hash(self):
        built = [i for i, step in enumerate(steps(self.job("wheels"))) if "name: Build" in step]
        record, _ = self.only("wheels", "wheel_hashes.py untested")
        (wheel, wheel_name), (hashes, hashes_name) = self.uploads("wheels")
        self.assertLess(max(built), record)
        self.assertLess(record, wheel)
        self.assertEqual(wheel_name, "${{ matrix.untested }}")
        self.assertEqual(hashes_name, "hash-of-${{ matrix.untested }}")
        for index in (wheel, hashes):
            step = steps(self.job("wheels"))[index]
            self.assertEqual(argument(step, "retention-days"), "3")
            # The name exists already when a failed job runs again.
            self.assertEqual(argument(step, "overwrite"), "true")
            self.assertEqual(argument(step, "if-no-files-found"), "error")

    def test_every_version_tests_the_wheel_with_the_recorded_hash(self):
        self.assertEqual(self.uploads("wheel-tests"), [])
        self.assertNotIn("Build", self.job("wheel-tests"))
        tests, _ = self.only("wheel-tests", "scripts/test_wheel.py")
        checks = [
            i
            for i, step in enumerate(steps(self.job("wheel-tests")))
            if "wheel_hashes.py tested" in step
        ]
        before, after = checks
        self.assertLess(before, tests)
        self.assertLess(tests, after)
        self.assert_takes_the_untested_wheel("wheel-tests")

    def test_a_release_takes_only_a_wheel_that_passed_every_version(self):
        self.assertIn("needs: [prepare, wheels, wheel-tests]", self.job("tested-wheels"))
        self.assertNotIn("always()", self.job("tested-wheels"))
        self.assertNotIn("Build", self.job("tested-wheels"))
        check, _ = self.only("tested-wheels", "wheel_hashes.py tested")
        [(upload, name)] = self.uploads("tested-wheels")
        self.assertLess(check, upload)
        self.assertEqual(name, "${{ matrix.artifact }}")
        self.assert_takes_the_untested_wheel("tested-wheels")
        for job in ("test", "publish"):
            _, download = self.only(job, "actions/download-artifact@")
            self.assertEqual(argument(download, "pattern"), "release-*")
        for name in ("untested-wheel-x86_64", "hash-of-untested-wheel-x86_64"):
            self.assertFalse(fnmatchcase(name, "release-*"))

    def test_no_download_takes_everything(self):
        for path in WORKFLOWS.glob("*.yml"):
            for step in steps(path.read_text(encoding="utf-8")):
                if "actions/download-artifact@" in step:
                    self.assertIsNotNone(argument(step, "pattern") or argument(step, "name"))

    def assert_takes_the_untested_wheel(self, job):
        found = {
            argument(step, "name"): argument(step, "path")
            for step in steps(self.job(job))
            if "actions/download-artifact@" in step
        }
        self.assertEqual(found["${{ matrix.untested }}"], "dist")
        self.assertEqual(found["hash-of-${{ matrix.untested }}"], "${{ runner.temp }}")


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
