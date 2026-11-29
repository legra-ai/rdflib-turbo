"""Supplementary installed-wheel SHACL pair; no rebuild, publication or budget change."""

import argparse
import json
import platform
import statistics
import sys
import tomllib
from pathlib import Path

from comparison_inputs import json_file, run
from comparison_replay_inputs import digest
from inference_comparison import ARMS, command, guarded
from shacl_comparison_inputs import prepare

ROOT = Path(__file__).resolve().parents[1]
BASE = "039d4129b13893147bba60cfc70b18bfb3cbb41e"
HEAD = "f2dcdb4a323f2995fff694f93b4aa92883b573ba"
PROVIDER = "104aca6135c5601790f364030645d69b31a53258"
CASES = [
    ("shapes", 1000, 10, "compile"),
    ("shapes", 1000, 100, "compile"),
    ("shapes", 10000, 1000, "compile"),
    ("shapes", 1000, 10, "validate"),
    ("shapes", 1000, 10, "prepared"),
    ("rules", 1000, 1, "validate"),
    ("sparql-patterns", 1000, 1, "validate"),
    ("rdfs", 1000, 1, "validate"),
    ("owlrl", 1000, 1, "validate"),
    ("rdfs", 10000, 1, "pipeline"),
    ("owlrl", 10000, 1, "pipeline"),
]


def verify_runtime_locks(base, head):
    def normalized(path):
        lock = tomllib.loads(path.read_text())
        for package in lock["package"]:
            if package["name"] == "rdflib-turbo":
                if package["version"] != "0.2.0a50" or set(package["source"]) != {"path"}:
                    raise ValueError("Expected the original local SDK wheel")
                package["source"]["path"] = "@original-sdk-wheel"
                for wheel in package.get("wheels", []):
                    wheel["hash"] = "@original-sdk-sha256"
            for requirement in package.get("metadata", {}).get("requires-dist", []):
                if requirement["name"] == "rdflib-turbo" and "path" in requirement:
                    requirement["path"] = "@original-sdk-wheel"
        return lock

    if normalized(base) != normalized(head):
        raise ValueError(
            "Paired runtime dependencies or settings differ beyond the original SDK wheel"
        )


def summarize(rows, cases):
    output = {}
    for case in cases:
        arms = {}
        complete = True
        for arm in ("base", "head"):
            selected = [row for row in rows if row["case"] == case and row["arm"] == arm]
            records = [
                record
                for row in selected
                if not row["guard"]
                for record in row["records"]
                if record.get("stage") == "measured" and record.get("oracle") is True
            ]
            complete &= len(selected) == len(records) == 4 and all(
                not row["guard"]
                and len(
                    [
                        record
                        for record in row["records"]
                        if record.get("stage") == "measured" and record.get("oracle") is True
                    ]
                )
                == 1
                for row in selected
            )
            arms[arm] = {}
            for metric in ("cpu_ns", "wall_ns", "peak_bytes"):
                values = [record[metric] for record in records]
                entry = {"values": values}
                if values:
                    entry["median"] = statistics.median(values)
                    entry["cv_percent"] = (
                        100 * statistics.stdev(values) / statistics.mean(values)
                        if len(values) > 1
                        else 100
                    )
                    complete &= entry["cv_percent"] <= 5 and min(values) > 0
                arms[arm][metric] = entry
        result = {"arms": arms, "status": "inconclusive"}
        if complete:
            ratios = {
                metric: arms["head"][metric]["median"] / arms["base"][metric]["median"]
                for metric in arms["base"]
            }
            result.update(
                ratios=ratios, status="pass" if max(ratios.values()) <= 1.05 else "regression"
            )
        output[case] = result
    return output


def sdk_inputs(inputs):
    request = json.loads((inputs / "request.json").read_text())
    if (request["base"], request["head"], request["python"], request["dependency_policy"]) != (
        BASE,
        HEAD,
        "3.13.18",
        "model-update",
    ):
        raise ValueError("Original SDK comparison cohort differs")
    receipts = {}
    for arm, commit in [("base", BASE), ("head", HEAD)]:
        root = inputs / arm
        receipt = json.loads((root / "receipt.json").read_text())
        before = json.loads((root / "start-attestation.json").read_text())
        if (
            receipt["commit"] != commit
            or before != json.loads((root / "end-attestation.json").read_text())
            or before["engine"] != receipt["expected_identity"]
        ):
            raise ValueError("Original source/installed SDK attestation changed")
        restored = {"expected_identity": receipt["expected_identity"]}
        for field, pattern, expected in [
            ("sdk", "wheels/*.whl", receipt["wheel_sha256"]),
            ("archive", "sdist/*.tar.gz", receipt["archive_sha256"]),
            ("model", "model/*.crate", receipt["model_source"]["archive_sha256"]),
        ]:
            matches = list(root.glob(pattern))
            if len(matches) != 1 or digest(matches[0]) != expected:
                raise ValueError("Original SDK archive/wheel/model changed")
            restored[field], restored[field + "_sha256"] = str(matches[0]), expected
        receipts[arm] = restored
    owl = inputs / "owl"
    record = json.loads((owl / "receipt.json").read_text())
    (wheel,) = owl.glob("wheels/*.whl")
    if digest(wheel) != record["wheel_sha256"]:
        raise ValueError("Original OWL companion wheel changed")
    for receipt in receipts.values():
        receipt.update(owl=str(wheel), owl_sha256=digest(wheel))
    return receipts


def facade_inputs(inputs, output):
    # Consume at the original provider revision in a private sibling namespace;
    # never let its declaration-peer extraction touch the shared Work checkout.
    namespace = output / "facade-proof"
    namespace.mkdir()
    provider = namespace / "rdflib-turbo"
    run(
        ["git", "clone", "--shared", "--no-checkout", ROOT, provider],
        output,
        output / "provider-clone.log",
    )
    run(
        ["git", "-C", provider, "checkout", "--detach", PROVIDER],
        output,
        output / "provider-checkout.log",
    )
    environment = namespace / "consume.env"
    run(
        [
            "uv",
            "run",
            "--no-project",
            "--python",
            "3.13.18",
            "python",
            "scripts/ci_facade.py",
            "consume",
            "--input",
            inputs,
            "--environment-file",
            environment,
        ],
        provider,
        output / "facade-consume.log",
    )
    values = dict(line.split("=", 1) for line in environment.read_text().splitlines())
    record = json.loads((inputs / "candidate-inputs.json").read_text())
    wheel = Path(values["SHACL_WHEEL"])
    fixture = Path(values["SHACL_SOURCE"]) / "benchmarks/matrix.py"
    if (
        digest(wheel) != record["candidate_wheel_sha256"]
        or digest(fixture) != record["archive_proof"]["files"]["benchmarks/matrix.py"]
    ):
        raise ValueError("Frozen facade/fixture changed after original consumption")
    rules = fixture.parent.parent / "tests/fixtures/pipeline-shapes.ttl"
    if digest(rules) != record["archive_proof"]["files"]["tests/fixtures/pipeline-shapes.ttl"]:
        raise ValueError("Original rules fixture changed")
    owl = Path(values["OWLRL_WHEEL"])
    owl_record = json.loads((inputs / "owlrl-inputs.json").read_text())
    if digest(owl) != owl_record["wheel_sha256"]:
        raise ValueError("Frozen facade OWL companion changed after original consumption")
    return {
        "owl": str(owl),
        "owl_sha256": digest(owl),
        "facade": str(wheel),
        "facade_sha256": digest(wheel),
        "fixture": str(fixture),
        "fixture_sha256": digest(fixture),
        "rules_fixture_sha256": digest(rules),
    }, Path(values["SHACL_SOURCE"]) / "uv.lock"


def runtime(path, receipt, frozen_lock, output):
    original = {
        package["name"]: package
        for package in tomllib.loads(frozen_lock.read_text())["package"]
        if "registry" in package["source"]
    }
    constraints = output / "registry-constraints.txt"
    constraints.write_text(
        "".join(
            f"{name}=={package['version']}\n"
            for name, package in sorted(original.items())
            if name not in {"rdflib-turbo", "pyshacl-turbo", "owlrl-turbo"}
        )
    )
    requirements = [
        f"{name}=={original[name]['version']}"
        for name in (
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
        )
    ]
    for index, invocation in enumerate(
        [
            [
                "uv",
                "init",
                "--bare",
                "--no-workspace",
                "--vcs",
                "none",
                "--name",
                "shacl-comparison-runtime",
                "--python",
                "3.13.18",
                path,
            ],
            [
                "uv",
                "add",
                "--project",
                path,
                "--no-sync",
                "--constraints",
                constraints,
                *requirements,
                receipt["sdk"],
                receipt["facade"],
                receipt["owl"],
            ],
            ["uv", "sync", "--project", path, "--locked", "--no-build"],
        ]
    ):
        run(invocation, output, output / f"{path.name}-{index}.log")
    packages = tomllib.loads((path / "uv.lock").read_text())["package"]
    verified = {}
    for package in packages:
        if "registry" in package["source"]:
            omitted = verify_registry_package(package, original[package["name"]])
            verified[package["name"]] = {
                "version": package["version"],
                "resolved_original_wheels": package["wheels"],
                "omitted_original_candidates": omitted,
            }
    json_file(
        output / (path.name + "-registry.json"),
        {"original_lock_sha256": digest(frozen_lock), "packages": verified},
    )


def verify_registry_package(package, original):
    # A narrower Python requirement can prune candidate wheels. Every artifact
    # that remains resolvable must still match the frozen original byte record.
    if any(package.get(key) != original.get(key) for key in ("name", "version", "source", "sdist")):
        raise ValueError("Runtime registry package differs from the frozen original lock")
    wheels = package.get("wheels", [])
    original_wheels = original.get("wheels", [])
    if not wheels or any(wheel not in original_wheels for wheel in wheels):
        raise ValueError("Runtime wheel artifact differs from the frozen original lock")
    if len({json.dumps(wheel, sort_keys=True) for wheel in wheels}) != len(wheels):
        raise ValueError("Runtime wheel inventory contains duplicate artifacts")
    return [wheel for wheel in original_wheels if wheel not in wheels]


def compare(output):
    if (
        platform.system() != "Linux"
        or platform.machine() != "x86_64"
        or sys.version.split()[0] != "3.13.18"
    ):
        raise ValueError("Original SDK wheels require Linux x86_64 and Python3.13.18")
    release = Path("/etc/os-release").read_text()
    if "ID=ubuntu" not in release or 'VERSION_ID="24.04"' not in release:
        raise ValueError("Expected the original Ubuntu24.04 runner contract")
    prepare(output)
    receipt = sdk_inputs(output / "sdk/inputs")
    facade, frozen_lock = facade_inputs(output / "facade/inputs", output)
    frozen = {str(path): digest(path) for path in output.rglob("*.zip")}
    json_file(
        output / "measurement-request.json",
        {
            "base": BASE,
            "head": HEAD,
            "cases": CASES,
            "order": ARMS,
            "python": "3.13.18",
            "wall_guard_seconds": 90,
            "rss_guard_mib": 1280,
            "original_zips": frozen,
            "worker_sha256": digest(ROOT / "scripts/shacl_comparison_worker.py"),
            "controller_sha256": digest(Path(__file__)),
        },
    )
    paths = {}
    for arm in ("base", "head"):
        receipt[arm].update(facade)
        paths[arm] = output / (arm + "-runtime")
        runtime(paths[arm], receipt[arm], frozen_lock, output)
        json_file(output / (arm + "-receipt.json"), receipt[arm])
    verify_runtime_locks(paths["base"] / "uv.lock", paths["head"] / "uv.lock")
    lock_hashes = {arm: digest(path / "uv.lock") for arm, path in paths.items()}
    rows, cases = [], []
    for kind, nodes, shapes, phase in CASES:
        case = f"{kind}-{nodes}-{shapes}-{phase}"
        cases.append(case)
        oracle = output / (f"oracle-{kind}-{nodes}-{shapes}.json")

        def invocation(arm, selected_phase):
            return command(
                paths[arm],
                "shacl_comparison_worker.py",
                "--receipt",
                output / (arm + "-receipt.json"),
                "--kind",
                kind,
                "--nodes",
                nodes,
                "--shapes",
                shapes,
                "--phase",
                selected_phase,
                "--oracle",
                oracle,
            )

        if not oracle.exists():
            result = guarded(invocation("base", "oracle"), output, 1000 + len(rows))
            if result["guard"] or not any(record.get("complete") for record in result["records"]):
                raise ValueError("Reference report oracle did not complete")
        for arm in ARMS:
            row = guarded(invocation(arm, phase), output, len(rows))
            row.update(case=case, arm=arm)
            rows.append(row)
            json_file(output / "raw-results.json", rows)
    if any(digest(Path(path)) != expected for path, expected in frozen.items()) or any(
        digest(paths[arm] / "uv.lock") != expected for arm, expected in lock_hashes.items()
    ):
        raise ValueError("Original archives or runtime locks changed during measurement")
    summary = summarize(rows, cases)
    json_file(output / "summary.json", summary)
    if any(case["status"] != "pass" for case in summary.values()):
        raise ValueError(
            "SHACL performance budget is not established; inspect complete retained samples"
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    compare(parser.parse_args().output.resolve())
