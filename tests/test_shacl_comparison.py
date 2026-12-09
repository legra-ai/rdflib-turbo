"""Supplementary measurements preserve all samples and the original cohort."""

import copy
import hashlib
import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from shacl_comparison import summarize, verify_runtime_locks


class SummaryTests(unittest.TestCase):
    def rows(self, ratio=1.0):
        return [
            {
                "case": "case",
                "arm": arm,
                "guard": None,
                "records": [
                    {
                        "stage": "measured",
                        "oracle": True,
                        "cpu_ns": 100 * (ratio if arm == "head" else 1),
                        "wall_ns": 100 * (ratio if arm == "head" else 1),
                        "peak_bytes": 100,
                    }
                ],
            }
            for arm in ("base", "head")
            for _ in range(4)
        ]

    def test_complete_pair_with_all_oracles_passes_unchanged_five_percent_budget(self):
        result = summarize(self.rows(1.04), ["case"])
        self.assertEqual(result["case"]["status"], "pass")
        self.assertEqual(result["case"]["ratios"]["wall_ns"], 1.04)

    def test_regression_is_reported_and_no_samples_are_removed(self):
        result = summarize(self.rows(1.06), ["case"])["case"]
        self.assertEqual(result["status"], "regression")
        self.assertEqual(len(result["arms"]["head"]["cpu_ns"]["values"]), 4)

    def test_missing_guarded_or_noisy_samples_cannot_pass(self):
        for change in ("missing", "guard", "noise", "oracle"):
            rows = copy.deepcopy(self.rows())
            if change == "missing":
                rows.pop()
            elif change == "guard":
                rows[0]["guard"] = "wall limit"
            elif change == "noise":
                rows[0]["records"][0]["wall_ns"] = 300
            else:
                rows[0]["records"][0]["oracle"] = False
            self.assertEqual(summarize(rows, ["case"])["case"]["status"], "inconclusive")

    def test_runtime_locks_allow_only_different_original_sdk_locations(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = '[[package]]\nname="rdflib-turbo"\nversion="0.2.0a50"\nsource={path="BASE.whl"}\n[[package]]\nname="rdflib"\nversion="7.6.0"\nsource={registry="https://pypi.org/simple"}\n'
            a, b = root / "base.lock", root / "head.lock"
            a.write_text(source)
            b.write_text(source.replace("BASE.whl", "HEAD.whl"))
            verify_runtime_locks(a, b)
            b.write_text(source.replace('version="7.6.0"', 'version="7.7.0"'))
            with self.assertRaises(ValueError):
                verify_runtime_locks(a, b)
            b.write_text(source.replace('version="0.2.0a50"', 'version="0.2.0a51"'))
            with self.assertRaises(ValueError):
                verify_runtime_locks(a, b)


class FacadeCohortTests(unittest.TestCase):
    def test_owl_wheel_comes_from_verified_facade_cohort(self):
        from shacl_comparison import facade_inputs

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            inputs, output = root / "inputs", root / "output"
            inputs.mkdir()
            output.mkdir()
            wheel, owl = inputs / "facade.whl", inputs / "owl.whl"
            wheel.write_bytes(b"facade")
            owl.write_bytes(b"frozen-owl")
            source = inputs / "source"
            (source / "benchmarks").mkdir(parents=True)
            fixture = source / "benchmarks/matrix.py"
            fixture.write_bytes(b"fixture")
            rules = source / "tests/fixtures/pipeline-shapes.ttl"
            rules.parent.mkdir(parents=True)
            rules.write_bytes(b"rules")

            def digest(path):
                return hashlib.sha256(path.read_bytes()).hexdigest()

            (inputs / "candidate-inputs.json").write_text(
                json.dumps(
                    {
                        "candidate_wheel_sha256": digest(wheel),
                        "archive_proof": {
                            "files": {
                                "benchmarks/matrix.py": digest(fixture),
                                "tests/fixtures/pipeline-shapes.ttl": digest(rules),
                            }
                        },
                    }
                )
            )
            (inputs / "owlrl-inputs.json").write_text(json.dumps({"wheel_sha256": digest(owl)}))

            def run(command, cwd, log):
                if "consume" in command:
                    (output / "facade-proof/consume.env").write_text(
                        f"SHACL_WHEEL={wheel}\nSHACL_SOURCE={source}\nOWLRL_WHEEL={owl}\n"
                    )

            with patch("shacl_comparison.run", side_effect=run):
                receipt, _ = facade_inputs(inputs, output)
            self.assertEqual(receipt["owl"], str(owl))
            self.assertEqual(receipt["owl_sha256"], digest(owl))


class WorkflowTests(unittest.TestCase):
    def test_manual_comparison_cannot_publish_and_retains_original_zip_evidence(self):
        import yaml

        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/shacl-comparison.yml"
        content = workflow.read_text()
        document = yaml.safe_load(content)
        self.assertEqual(set(document[True]), {"workflow_dispatch"})
        self.assertEqual(document["permissions"], {"contents": "read", "actions": "read"})
        (job,) = document["jobs"].values()
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertEqual(job["env"]["TURBO_ALIAS"], "0")
        self.assertIn("scripts/shacl_comparison.py", content)
        self.assertIn("sdk/original.zip", content)
        self.assertIn("facade/original.zip", content)
        self.assertNotIn("uv publish", content)
        self.assertNotIn("id-token:", content)
        self.assertNotIn("cargo build", content)


class OriginalSdkTests(unittest.TestCase):
    def test_changed_archive_source_identity_or_final_attestation_fails(self):
        from shacl_comparison import BASE, HEAD, sdk_inputs

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "request.json").write_text(
                json.dumps(
                    {
                        "base": BASE,
                        "head": HEAD,
                        "python": "3.13.18",
                        "dependency_policy": "model-update",
                    }
                )
            )
            for arm, commit in [("base", BASE), ("head", HEAD)]:
                path = root / arm
                for folder, name in [
                    ("wheels", "sdk.whl"),
                    ("sdist", "sdk.tar.gz"),
                    ("model", "model.crate"),
                ]:
                    (path / folder).mkdir(parents=True)
                    (path / folder / name).write_bytes(b"original")
                sha = hashlib.sha256(b"original").hexdigest()
                (path / "receipt.json").write_text(
                    json.dumps(
                        {
                            "commit": commit,
                            "expected_identity": {"engine": arm},
                            "wheel_sha256": sha,
                            "archive_sha256": sha,
                            "model_source": {"archive_sha256": sha},
                        }
                    )
                )
                for name in ("start-attestation.json", "end-attestation.json"):
                    (path / name).write_text(json.dumps({"engine": {"engine": arm}}))
            (root / "owl/wheels").mkdir(parents=True)
            (root / "owl/wheels/owl.whl").write_bytes(b"original")
            (root / "owl/receipt.json").write_text(json.dumps({"wheel_sha256": sha}))
            self.assertEqual(set(sdk_inputs(root)), {"base", "head"})
            archive = root / "head/sdist/sdk.tar.gz"
            archive.write_bytes(b"rewritten")
            with self.assertRaises(ValueError):
                sdk_inputs(root)
            archive.write_bytes(b"original")
            (root / "head/end-attestation.json").write_text("{}")
            with self.assertRaises(ValueError):
                sdk_inputs(root)
            (root / "head/end-attestation.json").write_text(
                json.dumps({"engine": {"engine": "head"}})
            )
            request = json.loads((root / "request.json").read_text())
            request["head"] = "f" * 40
            (root / "request.json").write_text(json.dumps(request))
            with self.assertRaises(ValueError):
                sdk_inputs(root)

    def test_duplicate_measurements_cannot_replace_a_missing_worker(self):
        rows = SummaryTests().rows()
        rows[0]["records"].append(copy.deepcopy(rows[0]["records"][0]))
        rows[1]["records"] = []
        self.assertEqual(summarize(rows, ["case"])["case"]["status"], "inconclusive")


class RuntimeConstraintTests(unittest.TestCase):
    def test_all_original_transitive_registry_versions_are_constrained_without_overriding_companion_wheel(
        self,
    ):
        from shacl_comparison import runtime

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            names = (
                "rdflib",
                "pyshacl",
                "pyoxigraph",
                "owlrl",
                "html5rdf",
                "packaging",
                "prettytable",
                "pyparsing",
                "wcwidth",
                "typing-extensions",
                "transitive",
                "owlrl-turbo",
            )
            packages = [
                {"name": name, "version": "1.0", "source": {"registry": "https://pypi.org/simple"}}
                for name in names
            ]
            text = "".join(
                f'[[package]]\nname="{p["name"]}"\nversion="1.0"\nsource={{registry="https://pypi.org/simple"}}\nwheels=[{{url="https://files.pythonhosted.org/{p["name"]}.whl",hash="sha256:original"}}]\n'
                for p in packages
            )
            frozen = root / "frozen.lock"
            frozen.write_text(text)
            destination = root / "runtime"
            calls = []

            def run(command, cwd, log):
                calls.append(command)
                destination.mkdir(exist_ok=True)
                (destination / "uv.lock").write_text(text)

            with patch("shacl_comparison.run", side_effect=run):
                runtime(
                    destination,
                    {"sdk": "sdk.whl", "facade": "facade.whl", "owl": "owl.whl"},
                    frozen,
                    root,
                )
            add = calls[1]
            self.assertIn("--constraints", add)
            constraints = Path(add[add.index("--constraints") + 1]).read_text()
            self.assertIn("transitive==1.0", constraints)
            self.assertNotIn("owlrl-turbo==", constraints)


class RegistryArtifactTests(unittest.TestCase):
    def package(self):
        return {
            "name": "pyoxigraph",
            "version": "0.5.13",
            "source": {"registry": "https://pypi.org/simple"},
            "sdist": {
                "url": "https://files.pythonhosted.org/original.tar.gz",
                "hash": "sha256:" + "a" * 64,
            },
            "wheels": [
                {
                    "url": f"https://files.pythonhosted.org/pkg-cp{python}-cp{python}-linux_x86_64.whl",
                    "hash": "sha256:" + digit * 64,
                }
                for python, digit in [(311, "b"), (313, "c")]
            ],
        }

    def test_python_specific_resolution_keeps_only_exact_original_artifacts(self):
        from shacl_comparison import verify_registry_package

        original = self.package()
        current = copy.deepcopy(original)
        current["wheels"] = current["wheels"][1:]
        self.assertEqual(verify_registry_package(current, original), original["wheels"][:1])

    def test_new_or_rewritten_artifacts_versions_sources_and_empty_inventory_fail(self):
        from shacl_comparison import verify_registry_package

        for mutation in ("hash", "url", "version", "source", "sdist", "empty"):
            current, original = self.package(), self.package()
            if mutation in {"hash", "url"}:
                current["wheels"][1][mutation] = "rewritten"
            elif mutation == "empty":
                current["wheels"] = []
            else:
                current[mutation] = "rewritten"
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                verify_registry_package(current, original)


class PeakMemoryUnitsTests(unittest.TestCase):
    @staticmethod
    def worker():
        spec = importlib.util.spec_from_file_location(
            "measured_rss_worker",
            Path(__file__).resolve().parents[1] / "scripts/shacl_comparison_worker.py",
        )
        module = importlib.util.module_from_spec(spec)
        resource = Mock(RUSAGE_SELF=0)
        resource.getrusage.return_value.ru_maxrss = 4096
        with patch.dict(sys.modules, {"resource": resource}):
            spec.loader.exec_module(module)
        return module

    def test_fresh_measurement_normalizes_platform_peak_units(self):
        worker = self.worker()
        for platform, expected in [("darwin", 4096), ("linux", 4096 * 1024)]:
            with (
                self.subTest(platform=platform),
                patch.object(worker.sys, "platform", platform),
            ):
                measured = worker.timed_call(lambda: True, self.assertTrue)
                self.assertEqual(measured["peak_bytes"], expected)

    def test_unknown_peak_units_fail_instead_of_guessing(self):
        worker = self.worker()
        with patch.object(worker.sys, "platform", "unsupported"):
            with self.assertRaisesRegex(RuntimeError, "RSS units"):
                worker.timed_call(lambda: True, self.assertTrue)
