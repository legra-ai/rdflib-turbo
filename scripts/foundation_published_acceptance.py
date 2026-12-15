"""Acceptance for the nine published ADR 0079 workload claims.

Worker provenance and complete correctness must be established before rows enter
this gate. This module computes no timings and provides no implementation or
artifact attestation. Supplementary native-Graph rows are separate obligations.
"""

import itertools
import statistics

ARMS = ("reference", "base", "head")
CASES = {
    "shared-rdfs-10000": {
        "speedup": 35.8,
        "worker": "companions",
        "operation": "pipeline_rdfs",
        "nodes": 10000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "shared-owlrl-10000": {
        "speedup": 11.8,
        "worker": "companions",
        "operation": "pipeline_owlrl",
        "nodes": 10000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "drop-in-rules-1000": {
        "speedup": 30.6,
        "worker": "drop-in",
        "operation": "rules",
        "nodes": 1000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "drop-in-sparql-patterns-1000": {
        "speedup": 125.5,
        "worker": "drop-in",
        "operation": "sparql-patterns",
        "nodes": 1000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "drop-in-rdfs-1000": {
        "speedup": 2.19,
        "worker": "drop-in",
        "operation": "rdfs",
        "nodes": 1000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "drop-in-owlrl-1000": {
        "speedup": 3.82,
        "worker": "drop-in",
        "operation": "owlrl",
        "nodes": 1000,
        "samples": {"time": 5, "memory": 7},
        "order": "rotate",
    },
    "matched-literal-reflexivity-1000": {
        "speedup": 11.2,
        "worker": "matched",
        "operation": "literal-reflexivity",
        "nodes": 1000,
        "samples": {"sample": 5},
        "order": "rotate",
    },
    "matched-literal-type-1000": {
        "speedup": 11.5,
        "worker": "matched",
        "operation": "literal-type",
        "nodes": 1000,
        "samples": {"sample": 5},
        "order": "rotate",
    },
    "nt-100000-default-str": {
        "speedup": 4.4,
        "worker": "nt",
        "operation": "default-str",
        "nodes": 100000,
        "samples": {"sample": 6},
        "order": "permutations",
    },
}


def schedule(count, order):
    """Freeze the complete child order; no missing or additional attempts."""
    if order == "permutations" and count == 6:
        return tuple(itertools.chain.from_iterable(itertools.permutations(ARMS)))
    if order != "rotate":
        raise ValueError("Unknown published measurement schedule")
    return tuple(arm for index in range(count) for arm in ARMS[index % 3 :] + ARMS[: index % 3])


def metric(values):
    return {
        "values": values,
        "median": statistics.median(values),
        "cv_percent": 100 * statistics.stdev(values) / statistics.mean(values),
    }


def acceptance(rows):
    """Require the full protocol, stable samples and both performance clauses."""
    expected = [
        (case, kind, arm)
        for case, spec in CASES.items()
        for kind, count in spec["samples"].items()
        for arm in schedule(count, spec["order"])
    ]
    actual = [(row["case"], row["kind"], row["arm"]) for row in rows]
    protocol = actual == expected and all(
        row.get("oracle") is True
        and not row.get("guard")
        and (row["kind"] == "memory" or row.get("warmup_complete") is True)
        for row in rows
    )
    result = {"status": "NOT_PASSED", "protocol_complete": protocol, "summary": {}}
    if not protocol:
        return result
    for case, spec in CASES.items():
        arms = {}
        for arm in ARMS:
            selected = [row for row in rows if row["case"] == case and row["arm"] == arm]
            arms[arm] = {}
            for name in ("cpu_ns", "wall_ns", "peak_bytes"):
                kind = (
                    "sample"
                    if "sample" in spec["samples"]
                    else ("memory" if name == "peak_bytes" else "time")
                )
                values = [row[name] for row in selected if row["kind"] == kind]
                if any(type(value) is not int or value <= 0 for value in values):
                    raise ValueError("Published measurements must be positive integer counters")
                arms[arm][name] = metric(values)
        stable = all(value["cv_percent"] <= 5 for arm in arms.values() for value in arm.values())
        ratios = {
            name: arms["head"][name]["median"] / arms["base"][name]["median"]
            for name in ("cpu_ns", "wall_ns", "peak_bytes")
        }
        speedup = arms["reference"]["wall_ns"]["median"] / arms["head"]["wall_ns"]["median"]
        minimum = spec["speedup"] * 0.95
        status = (
            "inconclusive"
            if not stable
            else ("pass" if max(ratios.values()) <= 1.05 and speedup >= minimum else "regression")
        )
        result["summary"][case] = {
            "status": status,
            "arms": arms,
            "paired_ratios": ratios,
            "speedup": speedup,
            "minimum_published_speedup": minimum,
        }
    if all(value["status"] == "pass" for value in result["summary"].values()):
        result["status"] = "PASS"
    return result
