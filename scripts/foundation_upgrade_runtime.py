"""Create paired original-wheel runtimes for the declared upgrade case."""

import tomllib
from pathlib import Path

from foundation_cohort_artifacts import write_json
from foundation_cohort_runtime import nt_runtime, pin, retain_runtime, sha
from foundation_published_worker import SOURCES
from foundation_upgrade_inputs import CASE
from shacl_comparison import runtime as original_runtime


def prepare(inputs, output, *, case=CASE):
    peers = inputs["peers"]
    source = Path(peers["SHACL_SOURCE"])
    frozen = source / "uv.lock"
    logs = output / "runtime-inputs"
    logs.mkdir()
    common = {
        "facade": peers["SHACL_WHEEL"],
        "facade_sha256": sha(peers["SHACL_WHEEL"]),
        "owl": peers["OWLRL_WHEEL"],
        "owl_sha256": sha(peers["OWLRL_WHEEL"]),
        "fixture": str(source / "benchmarks/matrix.py"),
        "fixture_sha256": sha(source / "benchmarks/matrix.py"),
        "rules_fixture_sha256": sha(source / "tests/fixtures/pipeline-shapes.ttl"),
        "published_sources": {name: sha(source / name) for name in SOURCES},
    }
    projects = {}
    for suite, builder in (("shacl", original_runtime), ("nt", nt_runtime)):
        projects[suite], locks, receipts = {}, {}, {}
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
            builder(project, receipt, frozen, logs)
            locks[arm] = tomllib.loads((project / "uv.lock").read_text())
            receipts[arm] = receipt
            projects[suite][arm] = {
                "project": str(project),
                "receipt": str(receipt_path),
                "inputs": retain_runtime(project, logs / f"{suite}-{arm}"),
            }
        # Versions differ only for the declared provider; every peer, reference
        # package and setting must still compare exactly before measurement.
        case.verify_runtimes(locks, receipts)
    write_json(output / "authority/paired-runtime-inputs.json", projects)
    return projects
