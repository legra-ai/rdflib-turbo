"""Measure the declared published upgrade using only original artifacts."""

import argparse
import os
import platform
from pathlib import Path

from foundation_cohort import attest, inventory, require_parent_interpreter
from foundation_cohort_artifacts import host_configuration, write_json
from foundation_cohort_host import snapshot
from foundation_cohort_measure import Measurement
from foundation_cohort_runtime import ALIASES, sha
from foundation_cohort_workloads import matched, nt
from foundation_upgrade_artifacts import prepare
from foundation_upgrade_inputs import BASE, COHORTS, HEAD, RUN, VERSIONS
from foundation_upgrade_runtime import prepare as runtimes

ROOT = Path(__file__).resolve().parent


def harness_inventory():
    return {path.name: sha(path) for path in sorted(ROOT.glob("*.py"))}


def compare(output):
    require_parent_interpreter()
    host = host_configuration(platform.system(), platform.machine())
    output.mkdir()
    os.environ.update(ALIASES)
    state = {
        "status": "RUNNING_NOT_PASSED",
        "base": BASE,
        "head": HEAD,
        "original_run": RUN,
        "provider_versions": VERSIONS,
        "model_cohorts": COHORTS,
        "host": platform.platform(),
        "artifact_host": host,
        "cpus": os.cpu_count(),
        "harness_sha256": harness_inventory(),
        "protocol": "No sample removal or retry; 5% median CPU/wall/absolute RSS, CV at most 5%; matched five samples per arm, SHACL/NT four",
    }
    write_json(output / "request.json", state)
    measurement = None
    try:
        write_json(output / "authority/host-start.json", snapshot())
        inputs = prepare(output, host)
        projects = runtimes(inputs, output)
        before = attest(projects, output, "start")
        frozen = inventory(output)
        locks = {
            str(Path(entry["project"]) / "uv.lock"): sha(Path(entry["project"]) / "uv.lock")
            for arms in projects.values()
            for entry in arms.values()
        }
        write_json(output / "authority/frozen-input-hashes.json", {**frozen, **locks})
        write_json(output / "authority/host-measurement-start.json", snapshot())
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
        if harness_inventory() != state["harness_sha256"]:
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
        try:
            write_json(output / "authority/host-end.json", snapshot())
        except Exception as error:
            state.update(status="NOT_PASSED", finalization_error=repr(error))
            if measurement is not None:
                measurement.state.update(status="NOT_PASSED", finalization_error=repr(error))
                measurement.save()
            raise
        finally:
            write_json(output / "request.json", state)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    compare(parser.parse_args().output.resolve())
