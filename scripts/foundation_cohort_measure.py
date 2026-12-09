"""Complete fixed-cohort protocol; retain every oracle, warmup and timed child."""

import statistics
from pathlib import Path

from foundation_cohort_artifacts import write_json
from foundation_cohort_runtime import command
from inference_comparison import ARMS, guarded
from shacl_comparison import CASES, summarize

ROOT = Path(__file__).resolve().parent
SHACL_CASES = tuple("-".join(map(str, case)) for case in CASES)
REQUIRED_CASES = (
    *SHACL_CASES,
    "matched-1000-literal-reflexivity",
    "matched-1000-literal-type",
    "nt-100000-default-str",
)


def schedule(case):
    """Preserve matched harness minimum of five samples per arm."""
    return (*ARMS, "head", "base") if case.startswith("matched-") else ARMS


def matched_summary(rows, case):
    arms = {}
    complete = True
    for arm in ("base", "head"):
        selected = [row for row in rows if row["case"] == case and row["arm"] == arm]
        records = [record for row in selected for record in row["records"]]
        complete &= (
            len(selected) == len(records) == 5
            and all(not row["guard"] and len(row["records"]) == 1 for row in selected)
            and all(
                record.get("oracle") is True and record.get("stage") == "measured"
                for record in records
            )
        )
        arms[arm] = {}
        for metric in ("cpu_ns", "wall_ns", "peak_bytes"):
            values = [record[metric] for record in records]
            entry = {"values": values}
            if len(values) > 1 and min(values) > 0:
                entry.update(
                    median=statistics.median(values),
                    cv_percent=100 * statistics.stdev(values) / statistics.mean(values),
                )
                complete &= entry["cv_percent"] <= 5
            else:
                complete = False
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
    return result


def acceptance(rows):
    """Missing or additional samples fail; existing CV and ratio limits apply."""
    summary = summarize(rows, (*SHACL_CASES, REQUIRED_CASES[-1]))
    summary.update(
        {
            case: matched_summary(rows, case)
            for case in REQUIRED_CASES
            if case.startswith("matched-")
        }
    )
    protocol = all(
        tuple(row["arm"] for row in rows if row["case"] == case) == schedule(case)
        for case in REQUIRED_CASES
    ) and all(row["case"] in REQUIRED_CASES for row in rows)
    return {
        "status": "PASS"
        if protocol and all(value["status"] == "pass" for value in summary.values())
        else "NOT_PASSED",
        "protocol_complete": protocol,
        "summary": summary,
    }


class Measurement:
    """One retained experiment; never retry, prune or substitute a sample."""

    def __init__(self, output):
        self.output = output
        output.mkdir()
        self.state = {"status": "RUNNING_NOT_PASSED", "oracles": [], "warmups": [], "samples": []}
        self.index = 0
        self.save()

    def save(self):
        write_json(self.output / "results.json", self.state)

    def invoke(self, args, category, case, arm):
        row = guarded(args, self.output, self.index)
        self.index += 1
        row.update(case=case, arm=arm)
        self.state[category].append(row)
        self.save()
        if row["guard"]:
            raise ValueError(f"Measurement guard failed: {case}: {row['guard']}")
        return row

    def shacl(self, projects):
        for case, name in zip(CASES, SHACL_CASES, strict=True):
            kind, nodes, shapes, phase = case
            oracle = self.output / f"{name}-oracle.json"

            def invocation(arm, selected):
                selected_project = projects["shacl"][arm]
                return command(
                    selected_project["project"],
                    ROOT / "shacl_comparison_worker.py",
                    "--receipt",
                    selected_project["receipt"],
                    "--kind",
                    kind,
                    "--nodes",
                    nodes,
                    "--shapes",
                    shapes,
                    "--phase",
                    selected,
                    "--oracle",
                    oracle,
                )

            result = self.invoke(invocation("base", "oracle"), "oracles", name, "base")
            if not any(record.get("complete") for record in result["records"]):
                raise ValueError("Reference report oracle did not complete")
            for arm in ("base", "head"):
                self.invoke(invocation(arm, phase), "warmups", name, arm)
            for arm in ARMS:
                self.invoke(invocation(arm, phase), "samples", name, arm)
            self.state["acceptance"] = acceptance(self.state["samples"])
            self.save()

    def finish(self):
        self.state["acceptance"] = acceptance(self.state["samples"])
        self.state["status"] = self.state["acceptance"]["status"]
        self.save()
        if self.state["status"] != "PASS":
            raise ValueError("Complete foundation acceptance is not established")
