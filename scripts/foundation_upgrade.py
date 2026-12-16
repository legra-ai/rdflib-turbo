"""Measure the declared published upgrade using only original artifacts."""

import argparse
import math
import os
import platform
from pathlib import Path

from foundation_cohort import attest, inventory, require_parent_interpreter
from foundation_cohort_artifacts import host_configuration, write_json
from foundation_cohort_host import snapshot
from foundation_cohort_measure import Measurement
from foundation_cohort_runtime import ALIASES, sha
from foundation_cohort_workloads import matched, nt
from foundation_comparison_finalize import finalize
from foundation_published import run as published
from foundation_published_acceptance import CASES as PUBLISHED_CASES
from foundation_upgrade_artifacts import prepare
from foundation_upgrade_facade import FACADE
from foundation_upgrade_inputs import CASE
from foundation_upgrade_runtime import prepare as runtimes

ROOT = Path(__file__).resolve().parent


def harness_inventory():
    return {path.name: sha(path) for path in sorted(ROOT.glob("*.py"))}


def require_host_capacity(record, cpus):
    """Reject observed oversubscription; the sample CV gate remains mandatory."""
    loads = record.get("load_average") if isinstance(record, dict) else None
    if (
        type(cpus) is not int
        or cpus <= 0
        or not isinstance(loads, list)
        or len(loads) != 3
        or any(
            isinstance(value, bool)
            or not isinstance(value, (int, float))
            or not math.isfinite(value)
            or value < 0
            for value in loads
        )
    ):
        raise ValueError("Complete finite host capacity evidence is required")
    if max(loads) > cpus:
        raise ValueError(f"Host load {loads} exceeds {cpus} logical CPUs: CPU capacity unavailable")


def compare(output, *, case=CASE, peer_preparer=None):
    require_parent_interpreter()
    host = host_configuration(platform.system(), platform.machine())
    output.mkdir()
    os.environ.update(ALIASES)
    state = {
        "status": "RUNNING_NOT_PASSED",
        "base": case.base,
        "head": case.head,
        "original_run": case.run,
        "provider_versions": dict(case.versions),
        "model_cohorts": {arm: dict(models) for arm, models in case.cohorts.items()},
        "comparison_facade": FACADE,
        "published_cases": PUBLISHED_CASES,
        "published_acceptance": "NOT_MEASURED",
        "host": platform.platform(),
        "artifact_host": host,
        "cpus": os.cpu_count(),
        "harness_sha256": harness_inventory(),
        "protocol": "No sample removal or retry; 5% median CPU/wall/absolute RSS, CV at most 5%; matched five samples per arm, SHACL/NT four",
    }
    write_json(output / "request.json", state)
    measurement = None
    try:
        initial_host = snapshot()
        write_json(output / "authority/host-start.json", initial_host)
        require_host_capacity(initial_host, state["cpus"])
        if peer_preparer is not None:
            inputs = prepare(output, host, case=case, peer_preparer=peer_preparer)
            projects = runtimes(inputs, output, case=case)
        elif case is CASE:
            inputs = prepare(output, host)
            projects = runtimes(inputs, output)
        else:
            inputs = prepare(output, host, case=case)
            projects = runtimes(inputs, output, case=case)
        before = attest(projects, output, "start")
        frozen = inventory(output)
        locks = {
            str(Path(entry["project"]) / "uv.lock"): sha(Path(entry["project"]) / "uv.lock")
            for arms in projects.values()
            for entry in arms.values()
        }
        write_json(output / "authority/frozen-input-hashes.json", {**frozen, **locks})
        measurement_host = snapshot()
        write_json(output / "authority/host-measurement-start.json", measurement_host)
        require_host_capacity(measurement_host, state["cpus"])
        measurement = Measurement(output / "measurements")
        measurement.shacl(projects)
        matched(measurement, projects, Path(inputs["peers"]["SHACL_SOURCE"]), before["shacl"])
        nt(measurement, projects)
        published_result = published(measurement, projects, inputs, before)
        state["published_acceptance"] = published_result["status"]
        after = attest(projects, output, "end")
        if (
            before != after
            or inventory(output) != frozen
            or any(sha(path) != expected for path, expected in locks.items())
        ):
            raise ValueError(
                "Original inputs, runtime locks or installed payloads changed during measurement"
            )
        if harness_inventory() != state["harness_sha256"]:
            raise ValueError("Measurement harness changed during the experiment")
        measurement.finish()
        if published_result["status"] != "PASS":
            raise ValueError("Published speedup acceptance is not established")
        state["status"] = "PASS"
    except Exception as error:
        state.update(status="NOT_PASSED", error=repr(error))
        if measurement is not None:
            measurement.state.update(status="NOT_PASSED", error=repr(error))
            measurement.save()
        raise
    finally:
        finalize(
            output,
            state,
            measurement,
            snapshot,
            validate_snapshot=lambda record: require_host_capacity(record, state["cpus"]),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    compare(parser.parse_args().output.resolve())
