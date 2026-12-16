"""Profile the exact retained floor failures without producing acceptance evidence."""

import argparse
import json
import os
import platform
import subprocess
from pathlib import Path

from foundation_attribution import MODES as EXISTING_MODES
from foundation_attribution import export_profile, require_unchanged
from foundation_cohort import attest, inventory, require_parent_interpreter
from foundation_cohort_artifacts import host_configuration, write_json
from foundation_cohort_host import snapshot
from foundation_cohort_runtime import ALIASES, command, sha
from foundation_cohort_workloads import read_proof
from foundation_final_inputs import CASE
from foundation_final_peers import prepare as final_peers
from foundation_published_acceptance import CASES as PUBLISHED_CASES
from foundation_published_packets import matched as matched_packet
from foundation_published_packets import original as original_packet
from foundation_published_worker import verify_sources
from foundation_upgrade import harness_inventory
from foundation_upgrade_artifacts import prepare
from foundation_upgrade_runtime import prepare as runtimes

ROOT = Path(__file__).resolve().parent
MODE = "foundation-floor-attribution"
MODES = (MODE, *EXISTING_MODES)
CASES = ("shared-rdfs-10000", "matched-literal-reflexivity-1000", "matched-literal-type-1000")


def require_selection(selected):
    if selected.get(MODE) is not True or any(
        selected.get(name) is not False for name in EXISTING_MODES
    ):
        raise ValueError("Select only floor attribution, with every other manual mode disabled")


def invocation(entry, peer, case, arm, *, profile=None, oracle=None, proof=None):
    if (
        case not in CASES
        or arm not in {"reference", "base", "head"}
        or ((arm == "reference") != (profile is None))
    ):
        raise ValueError("Expected the closed floor diagnostic selection")
    if case == "shared-rdfs-10000":
        if oracle is not None or proof is not None:
            raise ValueError("Expected the closed floor pipeline packet")
        args = command(
            entry["project"],
            ROOT / "foundation_published_worker.py",
            "--receipt",
            entry["receipt"],
            "--case",
            case,
            "--arm",
            arm,
            "--kind",
            "time",
        )
    else:
        if proof is None or ((arm == "reference") != (oracle is None)):
            raise ValueError("Expected the closed floor matched oracle/proof")
        job = {
            "kind": "correctness" if arm == "reference" else "sample",
            "backend": "reference" if arm == "reference" else "turbo",
            "width": 1000,
            "profile": PUBLISHED_CASES[case]["operation"],
        }
        job.update({"normalize": True} if arm == "reference" else {"oracle": str(oracle)})
        args = command(
            entry["project"],
            peer / "benchmarks/matched_graph_driver.py",
            "--worker",
            json.dumps(job),
            "--proof",
            proof,
        )
    if profile is not None:
        args[10:10] = ["-m", "cProfile", "-o", str(profile)]
    return args


def invoke(args, log):
    with log.open("w") as output, log.with_suffix(".stderr.log").open("w") as errors:
        subprocess.run(args, stdout=output, stderr=errors, check=True)
    return json.loads(log.read_text())


def frozen(projects, output, phase):
    return {
        "payload": inventory(output),
        "harness": harness_inventory(),
        "installed": attest(projects, output, phase),
        "locks": {
            str(Path(entry["project"]) / "uv.lock"): sha(Path(entry["project"]) / "uv.lock")
            for arms in projects.values()
            for entry in arms.values()
        },
    }


def diagnose(output, *, selection):
    output.mkdir()
    state = {
        "status": "INCOMPLETE_DIAGNOSTIC",
        "performance_eligible": False,
        "selection": {name: selection.get(name) for name in MODES},
        "base": CASE.base,
        "head": CASE.head,
        "original_run": CASE.run,
        "cases": CASES,
        "profiles": [],
        "purpose": "Original-worker attribution only; instrumented results cannot satisfy acceptance",
    }
    write_json(output / "diagnostic.json", state)
    try:
        require_selection(selection)
        require_parent_interpreter()
        if platform.system() != "Linux" or platform.machine() != "x86_64":
            raise ValueError("The retained floor diagnostic requires Linux x86_64")
        os.environ.update(ALIASES)
        write_json(output / "authority/host-start.json", snapshot())
        inputs = prepare(
            output,
            host_configuration(platform.system(), platform.machine()),
            case=CASE,
            peer_preparer=final_peers,
        )
        projects = runtimes(inputs, output, case=CASE)
        peer = Path(inputs["peers"]["SHACL_SOURCE"])
        before = frozen(projects, output, "start")
        write_json(output / "authority/frozen-inputs.json", before)
        folder = output / "profiles"
        folder.mkdir()
        for case in CASES:
            reference, oracle = None, None
            for arm in ("reference", "base", "head"):
                role = "base" if arm == "reference" else arm
                entry = projects["shacl"][role]
                receipt = json.loads(Path(entry["receipt"]).read_text())
                if verify_sources(receipt) != peer:
                    raise ValueError("Published fixture owner differs from the frozen peer")
                profile = None if arm == "reference" else folder / f"{case}-{arm}.pstats"
                proof = None if case == "shared-rdfs-10000" else folder / f"{case}-{arm}.json.gz"
                log = folder / f"{case}-{arm}.log"
                packet = invoke(
                    invocation(entry, peer, case, arm, profile=profile, oracle=oracle, proof=proof),
                    log,
                )
                if verify_sources(receipt) != peer:
                    raise ValueError("Original published fixture changed during profiling")
                if proof is None:
                    _, reference = original_packet(
                        packet, case, "time", arm, before["installed"]["shacl"][role], reference
                    )
                else:
                    if packet["sha256"] != sha(proof):
                        raise ValueError("Original matched worker proof changed")
                    value = read_proof(proof)
                    if arm == "reference":
                        if (
                            value["authority"]["native_sha256"]
                            or value["observation"]["before"]["normalize_literals"] is not True
                            or value["observation"].get("error") is not None
                        ):
                            raise ValueError(
                                "Complete normal-policy matched reference oracle required"
                            )
                        oracle = proof
                    else:
                        matched_packet(value, arm, before["installed"]["shacl"][role])
                if profile is not None:
                    write_json(profile.with_suffix(".json"), export_profile(profile))
                    state["profiles"].append(
                        {
                            "case": case,
                            "arm": arm,
                            "profile_sha256": sha(profile),
                            "worker_log_sha256": sha(log),
                        }
                    )
                    write_json(output / "diagnostic.json", state)
        require_unchanged(before, frozen(projects, output, "end"))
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
