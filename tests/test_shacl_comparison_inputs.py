"""Supplementary SHACL timings must use authenticated original workflow artifacts."""

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from shacl_comparison_inputs import download_original


class OriginalInputTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.archive = self.root / "fixture.zip"
        with ZipFile(self.archive, "w") as bundle:
            bundle.writestr("request.json", '{"original":true}')
        self.payload = self.archive.read_bytes()
        self.origin = {
            "id": 123,
            "event": "workflow_dispatch",
            "conclusion": "success",
            "head_sha": "a" * 40,
            "path": ".github/workflows/ci.yml",
            "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
        }
        self.inventory = None
        self.artifact = {
            "id": 456,
            "name": "original-inputs",
            "expired": False,
            "digest": "sha256:" + hashlib.sha256(self.payload).hexdigest(),
        }

    def download(self, event="workflow_dispatch"):
        def response(command):
            value = (
                {"artifacts": self.inventory if self.inventory is not None else [self.artifact]}
                if command[-1].endswith("/artifacts")
                else self.origin
            )
            return json.dumps(value).encode()

        def stream(command, *, stdout, check):
            self.assertTrue(check)
            self.assertTrue(command[-1].endswith("/artifacts/456/zip"))
            stdout.write(self.payload)

        with (
            patch("shacl_comparison_inputs.subprocess.check_output", side_effect=response),
            patch("shacl_comparison_inputs.subprocess.run", side_effect=stream),
        ):
            destination = self.root / ("result-" + str(len(list(self.root.iterdir()))))
            return download_original(123, "a" * 40, "original-inputs", destination, event=event)

    def test_download_preserves_original_zip_and_origin_receipts(self):
        path = self.download()
        self.assertEqual(json.loads((path / "request.json").read_text()), {"original": True})
        self.assertEqual((path.parent / "original.zip").read_bytes(), self.payload)
        self.assertEqual(json.loads((path.parent / "run.json").read_text()), self.origin)
        self.assertEqual(json.loads((path.parent / "artifact.json").read_text()), self.artifact)

    def test_exact_push_origin_requires_explicit_push_contract(self):
        self.origin["event"] = "push"
        with self.assertRaises(ValueError):
            self.download()
        self.assertTrue((self.download(event="push") / "request.json").is_file())

    def test_rejects_wrong_source_repository_workflow_or_status_before_download(self):
        for key, wrong in [
            ("id", 999),
            ("event", "pull_request"),
            ("conclusion", "failure"),
            ("head_sha", "b" * 40),
            ("path", ".github/workflows/other.yml"),
            ("head_repository", {"full_name": "other/rdflib-turbo"}),
        ]:
            with self.subTest(key=key):
                old = self.origin[key]
                self.origin[key] = wrong
                with self.assertRaises(ValueError):
                    self.download()
                self.origin[key] = old

    def test_rejects_expired_missing_or_rewritten_digest(self):
        for field, wrong in [("expired", True), ("digest", ""), ("digest", "sha256:" + "0" * 64)]:
            with self.subTest(field=field, value=wrong):
                old = self.artifact[field]
                self.artifact[field] = wrong
                with self.assertRaises(ValueError):
                    self.download()
                self.artifact[field] = old

    def test_rejects_missing_and_duplicate_named_artifacts(self):
        for inventory in ([], [self.artifact, self.artifact]):
            self.inventory = inventory
            with self.assertRaises(ValueError):
                self.download()

    def test_rejects_non_exact_requests_before_network_access(self):
        with patch("shacl_comparison_inputs.subprocess.check_output") as network:
            for run, sha, name, event in [
                (0, "a" * 40, "original-inputs", "push"),
                (123, "main", "original-inputs", "push"),
                (123, "a" * 40, "", "push"),
                (123, "a" * 40, "original-inputs", "pull_request"),
            ]:
                with self.assertRaises(ValueError):
                    download_original(run, sha, name, self.root / "invalid", event=event)
            network.assert_not_called()

    def test_rejects_path_escape_even_with_matching_zip_digest(self):
        with ZipFile(self.archive, "w") as bundle:
            bundle.writestr("../escaped", "forbidden")
        self.payload = self.archive.read_bytes()
        self.artifact["digest"] = "sha256:" + hashlib.sha256(self.payload).hexdigest()
        with self.assertRaises(ValueError):
            self.download()
        self.assertFalse((self.root / "result/escaped").exists())


class InputCommandTests(unittest.TestCase):
    def test_command_freezes_both_exact_original_workflow_authorities(self):
        from shacl_comparison_inputs import prepare

        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "new"
            with patch(
                "shacl_comparison_inputs.download_original", return_value=Path("inputs")
            ) as get:
                prepare(output)
            self.assertEqual(get.call_count, 2)
            self.assertEqual(
                get.call_args_list[0].args,
                (
                    46310648923,
                    "4260a9361a4a32f0b74f48fb6460754e00b3d506",
                    "performance-comparison-inputs",
                    output / "sdk",
                ),
            )
            self.assertEqual(get.call_args_list[0].kwargs, {"event": "workflow_dispatch"})
            self.assertEqual(
                get.call_args_list[1].args,
                (
                    46290273253,
                    "104aca6135c5601790f364030645d69b31a53258",
                    "candidate-facade-evidence",
                    output / "facade",
                ),
            )
            self.assertEqual(get.call_args_list[1].kwargs, {"event": "push"})
            self.assertEqual(
                json.loads((output / "request.json").read_text())["kind"],
                "supplementary-shacl-original-inputs",
            )
            with self.assertRaises(FileExistsError):
                prepare(output)
