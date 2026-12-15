"""Retain all original-workload samples for the nine published speedups."""

import json
from pathlib import Path

from foundation_cohort_runtime import command, sha
from foundation_cohort_workloads import read_proof
from foundation_published_acceptance import ARMS, CASES, acceptance, schedule
from foundation_published_packets import matched as matched_packet
from foundation_published_packets import nt as nt_packet
from foundation_published_packets import original as original_packet
from foundation_published_worker import verify_sources

ROOT = Path(__file__).resolve().parent
NT_SOURCE = "063547af91ca6f94cdf75e9e356c0d6edf32e6840c01b8558ec469e189fc532a"


class Runner:
    def __init__(self, measurement, projects, inputs, attestations):
        self.measurement, self.projects = measurement, projects
        self.peer = Path(inputs["peers"]["SHACL_SOURCE"])
        self.identities = attestations
        categories = (
            "published_children",
            "published_warmups",
            "published_oracles",
            "published_records",
        )
        if any(category in measurement.state for category in categories):
            raise ValueError(
                "Published measurement protocol has already started; retain its records"
            )
        for category in categories:
            measurement.state[category] = []

    def project(self, suite, arm):
        role = "base" if arm == "reference" else arm
        return self.projects[suite][role], self.identities[suite][role]

    def invoke(self, arguments, category, case, arm):
        row = self.measurement.invoke(arguments, category, case, arm)
        if row["guard"] or row["exit_code"] or len(row["records"]) != 1:
            raise ValueError("Expected one complete original published worker packet")
        return row["records"][0]

    def retain(self, row, case, kind, arm):
        self.measurement.state["published_records"].append(
            {**row, "case": case, "kind": kind, "arm": arm}
        )
        self.measurement.save()

    def original_cases(self):
        for case, spec in CASES.items():
            if spec["worker"] not in {"companions", "drop-in"}:
                continue
            reference = None
            for kind, count in spec["samples"].items():
                for arm in schedule(count, spec["order"]):
                    project, identity = self.project("shacl", arm)
                    arguments = command(
                        project["project"],
                        ROOT / "foundation_published_worker.py",
                        "--receipt",
                        project["receipt"],
                        "--case",
                        case,
                        "--arm",
                        arm,
                        "--kind",
                        kind,
                    )
                    if spec["worker"] == "drop-in":
                        oracle = (
                            self.measurement.output
                            / f"{spec['operation']}-1000-1-validate-oracle.json"
                        )
                        arguments += ["--oracle", str(oracle)]
                    packet = self.invoke(arguments, "published_children", case, arm)
                    row, reference = original_packet(packet, case, kind, arm, identity, reference)
                    self.retain(row, case, kind, arm)

    def matched_child(self, case, arm, job, category):
        project, _ = self.project("shacl", arm)
        receipt = json.loads(Path(project["receipt"]).read_text())
        verify_sources(receipt)
        proof = self.measurement.output / f"published-matched-{self.measurement.index:03d}.json.gz"
        arguments = command(
            project["project"],
            self.peer / "benchmarks/matched_graph_driver.py",
            "--worker",
            json.dumps(job),
            "--proof",
            proof,
        )
        packet = self.invoke(arguments, category, case, arm)
        if packet["sha256"] != sha(proof):
            raise ValueError("Published matched proof differs from its original worker output")
        verify_sources(receipt)
        return read_proof(proof), proof

    def matched_cases(self):
        for case, spec in CASES.items():
            if spec["worker"] != "matched":
                continue
            value, oracle = self.matched_child(
                case,
                "reference",
                {
                    "kind": "correctness",
                    "backend": "reference",
                    "width": 1000,
                    "profile": spec["operation"],
                    "normalize": True,
                },
                "published_oracles",
            )
            if (
                value["authority"]["native_sha256"]
                or value["observation"]["before"]["normalize_literals"] is not True
                or value["observation"].get("error") is not None
            ):
                raise ValueError("Complete normal-policy reference matched oracle is required")
            phases = [
                ("published_warmups", ARMS),
                ("published_children", schedule(spec["samples"]["sample"], spec["order"])),
            ]
            for category, arms in phases:
                for arm in arms:
                    value, _ = self.matched_child(
                        case,
                        arm,
                        {
                            "kind": "sample",
                            "backend": "reference" if arm == "reference" else "turbo",
                            "width": 1000,
                            "profile": spec["operation"],
                            "oracle": str(oracle),
                        },
                        category,
                    )
                    _, identity = self.project("shacl", arm)
                    row = matched_packet(value, arm, identity)
                    if category == "published_children":
                        self.retain(row, case, "sample", arm)

    def nt_case(self):
        if sha(ROOT / "benchmark_nt.py") != NT_SOURCE:
            raise ValueError("N-Triples published fixture, timing or oracle source changed")
        case = "nt-100000-default-str"
        spec, reference = CASES[case], None
        phases = [
            ("published_warmups", ARMS),
            ("published_children", schedule(spec["samples"]["sample"], spec["order"])),
        ]
        for category, arms in phases:
            for arm in arms:
                project, identity = self.project("nt", arm)
                raw = self.invoke(
                    command(
                        project["project"],
                        ROOT / "benchmark_nt.py",
                        "--arm",
                        "python" if arm == "reference" else "candidate",
                        "--scope",
                        "default",
                        "--encoding",
                        "str",
                        "--rows",
                        99997,
                    ),
                    category,
                    case,
                    arm,
                )
                row, reference = nt_packet(raw, arm, identity, reference)
                if category == "published_children":
                    self.retain(row, case, "sample", arm)
        if sha(ROOT / "benchmark_nt.py") != NT_SOURCE:
            raise ValueError("N-Triples worker changed during the published comparison")


def run(measurement, projects, inputs, attestations):
    runner = Runner(measurement, projects, inputs, attestations)
    runner.original_cases()
    runner.matched_cases()
    runner.nt_case()
    result = acceptance(measurement.state["published_records"])
    measurement.state["published_acceptance"] = result
    measurement.save()
    return result
