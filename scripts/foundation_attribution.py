"""Profile the retained small-shape pair; never produce acceptance evidence."""

import argparse
import json
import os
import platform
import pstats
import subprocess
from pathlib import Path

from foundation_cohort import attest, inventory, require_parent_interpreter
from foundation_cohort_artifacts import host_configuration, write_json
from foundation_cohort_host import snapshot
from foundation_cohort_runtime import ALIASES, command, sha
from foundation_current_inputs import CASE
from foundation_upgrade import harness_inventory
from foundation_upgrade_artifacts import prepare
from foundation_upgrade_runtime import prepare as runtimes

ROOT = Path(__file__).resolve().parent
PHASES = ("compile", "prepared", "validate")
MODES = (
    "foundation-phase-attribution",
    "foundation-current-comparison",
    "foundation-upgrade-comparison",
    "foundation-cohort-comparison",
    "inference-comparison",
)


def require_selection(selected):
    if selected.get(MODES[0]) is not True or any(
        selected.get(name) is not False for name in MODES[1:]
    ):
        raise ValueError("Select only phase attribution; acceptance and release are separate")


def invocation(entry, phase, oracle, profile=None):
    if (phase == "oracle" and profile is not None) or (
        phase != "oracle" and (phase not in PHASES or profile is None)
    ):
        raise ValueError("Expected the closed diagnostic phase/profile selection")
    args = command(
        entry["project"],
        ROOT / "shacl_comparison_worker.py",
        "--receipt",
        entry["receipt"],
        "--kind",
        "shapes",
        "--nodes",
        1000,
        "--shapes",
        10,
        "--phase",
        phase,
        "--oracle",
        oracle,
    )
    if profile is not None:
        args[10:10] = ["-m", "cProfile", "-o", str(profile)]
    return args


def require_unchanged(before, after):
    if before != after:
        raise ValueError("Original inputs, locks, harness or installed payloads changed")


def export_profile(path):
    return [
        {
            "file": file,
            "line": line,
            "name": name,
            "primitive_calls": primitive,
            "calls": calls,
            "own_seconds": own,
            "cumulative_seconds": cumulative,
        }
        for (file, line, name), (primitive, calls, own, cumulative, _) in sorted(
            pstats.Stats(str(path)).stats.items()
        )
    ]


def diagnose(output, *, selection):
    require_selection(selection)
    require_parent_interpreter()
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("This retained regression requires the Linux x86_64 diagnostic host")
    host = host_configuration(platform.system(), platform.machine())
    output.mkdir()
    os.environ.update(ALIASES)
    state = {
        "status": "INCOMPLETE_DIAGNOSTIC",
        "performance_eligible": False,
        "selection": {name: selection[name] for name in MODES},
        "base": CASE.base,
        "head": CASE.head,
        "original_run": CASE.run,
        "phases": PHASES,
        "profiles": [],
        "purpose": "Phase attribution only; instrumented timings cannot replace acceptance",
    }
    write_json(output / "diagnostic.json", state)
    try:
        write_json(output / "authority/host-start.json", snapshot())
        inputs = prepare(output, host, case=CASE)
        projects = runtimes(inputs, output, case=CASE)

        def frozen(phase):
            return {
                "payload": inventory(output),
                "harness": harness_inventory(),
                "installed": attest(projects, output, phase),
                "lock": {
                    str(Path(entry["project"]) / "uv.lock"): sha(Path(entry["project"]) / "uv.lock")
                    for arms in projects.values()
                    for entry in arms.values()
                },
            }

        before = frozen("start")
        write_json(output / "authority/frozen-inputs.json", before)
        profiles = output / "profiles"
        profiles.mkdir()
        oracle = profiles / "oracle.json"

        def run(args, log):
            with log.open("w") as stream:
                subprocess.run(args, stdout=stream, stderr=subprocess.STDOUT, check=True)

        run(invocation(projects["shacl"]["base"], "oracle", oracle), profiles / "oracle.log")
        for phase in PHASES:
            for arm in ("base", "head"):
                profile = profiles / f"{phase}-{arm}.pstats"
                run(
                    invocation(projects["shacl"][arm], phase, oracle, profile),
                    profiles / f"{phase}-{arm}.log",
                )
                write_json(profile.with_suffix(".json"), export_profile(profile))
                state["profiles"].append(
                    {"phase": phase, "arm": arm, "profile_sha256": sha(profile)}
                )
                write_json(output / "diagnostic.json", state)
        require_unchanged(before, frozen("end"))
        write_json(output / "authority/host-end.json", snapshot())
        state["status"] = "COMPLETE_DIAGNOSTIC_ONLY"
    except Exception as error:
        state["error"] = repr(error)
        raise
    finally:
        write_json(output / "diagnostic.json", state)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    diagnose(
        parser.parse_args().output.resolve(),
        selection=json.loads(os.environ["FOUNDATION_SELECTION"]),
    )
