"""Paired, hash-pinned native-UV environments; no source implementation imports."""

import hashlib
import shutil
import tomllib
from pathlib import Path

from foundation_cohort_artifacts import run, write_json
from foundation_cohort_inputs import verify_runtime_pair
from shacl_comparison import runtime as original_runtime
from shacl_comparison import verify_registry_package

PYTHON = "3.13.18"
ALIASES = {
    name: "0"
    for name in ("TURBO_ALIAS", "RDFLIB_TURBO_ALIAS", "PYSHACL_TURBO_ALIAS", "OWLRL_TURBO_ALIAS")
}


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def retain_runtime(project, destination):
    destination.mkdir()
    for name in ("pyproject.toml", "uv.lock", ".python-version"):
        shutil.copyfile(project / name, destination / name)
    return {name: sha(project / name) for name in ("pyproject.toml", "uv.lock", ".python-version")}


def pin(project):
    project.mkdir()
    run(["uv", "python", "pin", "--directory", project, PYTHON])


def nt_runtime(project, receipt, frozen, logs):
    original = {
        p["name"]: p
        for p in tomllib.loads(frozen.read_text())["package"]
        if "registry" in p["source"]
    }
    constraints = logs / "nt-registry-constraints.txt"
    constraints.write_text(
        "".join(
            f"{name}=={row['version']}\n"
            for name, row in sorted(original.items())
            if name not in {"rdflib-turbo", "pyshacl-turbo", "owlrl-turbo"}
        )
    )
    commands = [
        [
            "uv",
            "init",
            "--bare",
            "--no-workspace",
            "--vcs",
            "none",
            "--name",
            "foundation-nt-runtime",
            "--python",
            PYTHON,
            project,
        ],
        [
            "uv",
            "add",
            "--project",
            project,
            "--no-sync",
            "--constraints",
            constraints,
            "rdflib==7.6.0",
            receipt["sdk"],
        ],
        ["uv", "sync", "--project", project, "--locked", "--no-build"],
    ]
    for index, command in enumerate(commands):
        run(command, log=logs / f"{project.name}-{index}.log")
    for package in tomllib.loads((project / "uv.lock").read_text())["package"]:
        if "registry" in package["source"]:
            verify_registry_package(package, original[package["name"]])
        if package["name"] == "pyoxigraph":
            raise ValueError("N-Triples workers prohibit the optional PyOxigraph package")


def prepare(inputs, output):
    values = inputs["peers"]
    peer_source = Path(values["SHACL_SOURCE"])
    frozen = peer_source / "uv.lock"
    logs = output / "runtime-inputs"
    logs.mkdir()
    common = {
        "facade": values["SHACL_WHEEL"],
        "facade_sha256": sha(values["SHACL_WHEEL"]),
        "owl": values["OWLRL_WHEEL"],
        "owl_sha256": sha(values["OWLRL_WHEEL"]),
        "fixture": str(peer_source / "benchmarks/matrix.py"),
        "fixture_sha256": sha(peer_source / "benchmarks/matrix.py"),
        "rules_fixture_sha256": sha(peer_source / "tests/fixtures/pipeline-shapes.ttl"),
    }
    receipts, projects, locks = {}, {}, {}
    for suite in ("shacl", "nt"):
        receipts[suite], projects[suite], locks[suite] = {}, {}, {}
        for arm in ("base", "head"):
            wheel = inputs["wheels"][arm]
            receipt = {
                **common,
                "sdk": wheel,
                "sdk_sha256": sha(wheel),
                "expected_identity": inputs["sources"][arm]["expected_identity"],
            }
            receipt_path = logs / f"{suite}-{arm}-receipt.json"
            write_json(receipt_path, receipt)
            project = output / "work" / f"{suite}-{arm}"
            pin(project)
            if suite == "shacl":
                original_runtime(project, receipt, frozen, logs)
            else:
                nt_runtime(project, receipt, frozen, logs)
            receipts[suite][arm], projects[suite][arm] = (
                receipt,
                {"project": str(project), "receipt": str(receipt_path)},
            )
            locks[suite][arm] = tomllib.loads((project / "uv.lock").read_text())
            projects[suite][arm]["inputs"] = retain_runtime(project, logs / f"{suite}-{arm}")
        verify_runtime_pair(locks[suite], receipts[suite], "0.2.0a61")
    write_json(output / "authority" / "paired-runtime-inputs.json", projects)
    return projects


def command(project, script, *arguments):
    return [
        "uv",
        "run",
        "--project",
        str(project),
        "--python",
        PYTHON,
        "--locked",
        "python",
        "-I",
        "-B",
        str(script),
        *map(str, arguments),
    ]
