"""Installed artifacts and report oracles must bind every SHACL timing."""

import hashlib
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile

import pytest

if sys.platform == "win32":
    # The worker measures peak RSS through the POSIX-only resource module, so it
    # cannot even be imported on Windows; its measurements run on Linux hosts.
    pytest.skip("The SHACL comparison worker is POSIX-only", allow_module_level=True)

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
spec = importlib.util.spec_from_file_location(
    "shacl_worker", SCRIPTS / "shacl_comparison_worker.py"
)
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)


class WorkerTests(unittest.TestCase):
    def test_complete_payload_comparison_rejects_changed_extra_and_missing_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package = root / "example"
            package.mkdir()
            (package / "__init__.py").write_text("original")
            wheel = root / "example.whl"
            with ZipFile(wheel, "w") as archive:
                archive.writestr("example/__init__.py", "original")
            expected = hashlib.sha256(wheel.read_bytes()).hexdigest()
            worker.verify_payload("example", package, wheel, expected, root)
            (package / "__init__.py").write_text("changed")
            with self.assertRaises(ValueError):
                worker.verify_payload("example", package, wheel, expected, root)
            (package / "__init__.py").write_text("original")
            (package / "extra.py").write_text("extra")
            with self.assertRaises(ValueError):
                worker.verify_payload("example", package, wheel, expected, root)
            (package / "__init__.py").unlink()
            with self.assertRaises(ValueError):
                worker.verify_payload("example", package, wheel, expected, root)

    def test_source_import_and_changed_original_wheel_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package = root / "example"
            package.mkdir()
            wheel = root / "example.whl"
            wheel.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                worker.verify_payload("example", package, wheel, "0" * 64, root)
            with self.assertRaises(ValueError):
                worker.verify_payload("example", package, wheel, "0" * 64, root / "venv")

    def test_oracle_runs_after_timing_and_failure_cannot_produce_measurement(self):
        events = []

        def operation():
            events.append("operation")
            return "report"

        def oracle(result):
            self.assertEqual(result, "report")
            events.append("oracle")

        def clock():
            events.append("clock")
            return len(events)

        with (
            patch.object(worker.time, "perf_counter_ns", side_effect=clock),
            patch.object(worker.time, "process_time_ns", side_effect=clock),
        ):
            measurement = worker.timed_call(operation, oracle)
        self.assertEqual(events, ["clock", "clock", "operation", "clock", "clock", "oracle"])
        self.assertGreater(measurement["wall_ns"], 0)
        with self.assertRaisesRegex(RuntimeError, "mismatch"):
            worker.timed_call(
                operation, lambda result: (_ for _ in ()).throw(RuntimeError("mismatch"))
            )

    def test_fixture_module_is_not_loaded_when_original_archive_hash_differs(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "matrix.py"
            source.write_text('raise RuntimeError("executed unverified source")')
            with self.assertRaises(ValueError):
                worker.fixture_module(source, "0" * 64)
