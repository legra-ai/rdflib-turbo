"""Measure one exact foundation cohort using retained original release artifacts."""

import argparse
import json
import os
import platform
import subprocess
import sys
from pathlib import Path

from foundation_cohort_artifacts import (
    BASE,
    HEAD,
    PRODUCER,
    RUN,
    host_configuration,
    prepare,
    write_json,
)
from foundation_cohort_host import snapshot
from foundation_cohort_measure import ROOT, Measurement
from foundation_cohort_runtime import ALIASES, command, sha
from foundation_cohort_runtime import prepare as runtimes
from foundation_cohort_workloads import matched, nt


def require_parent_interpreter():
    if not sys.dont_write_bytecode:
        raise ValueError(
            "Disable parent bytecode writes with python -B before opening original inputs"
        )


def inventory(output):
    return {
        str(path): sha(path)
        for folder in (output / "originals", output / "runtime-inputs")
        for path in sorted(folder.rglob("*"))
        if path.is_file()
    }


def attest(projects, output, phase):
    values = {}
    for suite, arms in projects.items():
        values[suite] = {}
        for arm, entry in arms.items():
            result = json.loads(
                subprocess.check_output(
                    command(
                        entry["project"],
                        ROOT / "foundation_cohort_attest.py",
                        "--receipt",
                        entry["receipt"],
                        "--suite",
                        suite,
                    ),
                    text=True,
                )
            )
            values[suite][arm] = result
    write_json(output / "authority" / f"{phase}-installed-attestation.json", values)
    return values


def compare(output):
    require_parent_interpreter()
    host = host_configuration(platform.system(), platform.machine())
    output.mkdir()
    os.environ.update(ALIASES)
    state = {
        "status": "RUNNING_NOT_PASSED",
        "base": BASE,
        "head": HEAD,
        "original_producer": PRODUCER,
        "original_run": RUN,
        "host": platform.platform(),
        "artifact_host": host,
        "cpus": os.cpu_count(),
        "harness_sha256": {
            str(path.relative_to(ROOT)): sha(path) for path in sorted(ROOT.glob("*.py"))
        },
        "protocol": "No sample removal or retry; 5% median CPU/wall/absolute RSS, CV at most 5%; matched five samples per arm, SHACL/NT four",
    }
    write_json(output / "request.json", state)
    measurement = None
    try:
        write_json(output / "authority" / "host-start.json", snapshot())
        inputs = prepare(output, host)
        projects = runtimes(inputs, output)
        before = attest(projects, output, "start")
        frozen = inventory(output)
        locks = {
            str(Path(entry["project"]) / "uv.lock"): sha(Path(entry["project"]) / "uv.lock")
            for arms in projects.values()
            for entry in arms.values()
        }
        write_json(output / "authority" / "frozen-input-hashes.json", {**frozen, **locks})
        write_json(output / "authority" / "host-measurement-start.json", snapshot())
        measurement = Measurement(output / "measurements")
        measurement.shacl(projects)
        matched(measurement, projects, Path(inputs["peers"]["SHACL_SOURCE"]), before["shacl"])
        nt(measurement, projects)
        after = attest(projects, output, "end")
        if (
            before != after
            or inventory(output) != frozen
            or any(sha(path) != expected for path, expected in locks.items())
        ):
            raise ValueError(
                "Original inputs, runtime locks or installed payloads changed during measurement"
            )
        if state["harness_sha256"] != {
            str(path.relative_to(ROOT)): sha(path) for path in sorted(ROOT.glob("*.py"))
        }:
            raise ValueError("Measurement harness changed during the experiment")
        measurement.finish()
        state["status"] = "PASS"
    except Exception as error:
        state.update(status="NOT_PASSED", error=repr(error))
        if measurement is not None:
            measurement.state.update(status="NOT_PASSED", error=repr(error))
            measurement.save()
        raise
    finally:
        write_json(output / "request.json", state)
        write_json(output / "authority" / "host-end.json", snapshot())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    compare(parser.parse_args().output.resolve())
