"""Original published pipeline and RDFLib-input drop-in measurements."""

import argparse
import importlib.util
import json
import sys
from pathlib import Path

# Isolated children explicitly load this frozen harness alongside installed wheels.
sys.path.insert(0, str(Path(__file__).resolve().parent))

from foundation_cohort_runtime import sha
from foundation_published_acceptance import CASES
from shacl_comparison_worker import (
    attest,
    fixture_module,
    ordered_nt_input,
    require_input_identity,
    timed_call,
)

SOURCES = (
    "benchmarks/companions.py",
    "benchmarks/inference_fanout.py",
    "benchmarks/matrix.py",
    "tests/fixtures/pipeline-shapes.ttl",
    "benchmarks/matched_graph_driver.py",
    "benchmarks/matched_graph_worker.py",
    "benchmarks/matched_graph_sampling.py",
    "benchmarks/matched_graph_authority.py",
    "benchmarks/matched_graph_fanout.py",
    "benchmarks/releases.py",
    "scripts/provider_registry.py",
    "tests/upstream_support/process_launch.py",
)


def verify_sources(receipt):
    root = Path(receipt["fixture"]).resolve(strict=True).parents[1]
    expected = receipt["published_sources"]
    if set(expected) != set(SOURCES):
        raise ValueError("Complete original published worker source identities are required")
    for name, digest in expected.items():
        path = root / name
        if not path.resolve(strict=True).is_relative_to(root) or sha(path) != digest:
            raise ValueError("Original published worker source changed")
    if expected["benchmarks/matrix.py"] != receipt["fixture_sha256"]:
        raise ValueError("Published and supplementary fixtures differ")
    return root


def pipeline(original, operation, backend, kind):
    if operation not in {"pipeline_rdfs", "pipeline_owlrl"} or backend not in {
        "reference",
        "turbo_shared",
    }:
        raise ValueError("Expected the original shared dataset pipeline")
    if kind not in {"time", "memory"}:
        raise ValueError("Expected separate timing or cold-memory measurement")
    raw = original.worker({"operation": operation, "nodes": 10000, "backend": backend}, 1, kind)
    observation = raw["observation"]
    if (
        not isinstance(observation, dict)
        or not isinstance(observation.get("closure"), dict)
        or not {"ordinary", "full", "generalized_triples"}.issubset(observation["closure"])
        or not isinstance(observation.get("report"), dict)
        or not {"conforms", "graph", "text"}.issubset(observation["report"])
    ):
        raise ValueError("Published observations require complete closure and report data")
    count = 2 if kind == "time" else 1
    if (
        raw["stable"] is not True
        or len(raw["observations"]) != count
        or any(value != raw["observation"] for value in raw["observations"])
        or not {"closure", "report"}.issubset(raw["observation"])
    ):
        raise ValueError("Complete stable pipeline observations and warmup evidence are required")
    expected = 1 if kind == "time" else 0
    if len(raw["samples_ns"]) != expected or len(raw["samples_cpu_ns"]) != expected:
        raise ValueError("Expected exactly one timed sample or one cold-memory operation")
    counters = [*raw["samples_ns"], *raw["samples_cpu_ns"], raw["peak_rss_bytes"]]
    if any(type(value) is not int or value <= 0 for value in counters):
        raise ValueError("Published worker counters must be positive integers")
    return {
        "cpu_ns": raw["samples_cpu_ns"][0] if kind == "time" else None,
        "wall_ns": raw["samples_ns"][0] if kind == "time" else None,
        "peak_bytes": raw["peak_rss_bytes"],
        "warmup_complete": kind == "time",
        "worker_records": raw,
    }


def drop_in(matrix, operation, backend, kind, expected, measure, verify_input):
    if operation not in {"rules", "sparql-patterns", "rdfs", "owlrl"} or kind not in {
        "time",
        "memory",
    }:
        raise ValueError("Expected an original published drop-in workload")
    if backend not in {"reference", "turbo"}:
        raise ValueError("Expected an explicit reference or turbo backend")
    case = matrix.make_case(operation, 1000, 1)
    verify_input(case)
    data, shapes = case["data"], case["shapes"]
    count = len(data)
    validate = matrix.pyshacl.validate if backend == "reference" else matrix.turbo.validate

    def invoke():
        return validate(data, shacl_graph=shapes, **case["options"])

    def oracle(result):
        matrix.require_same_report(expected, result, case["name"])
        if len(data) != count:
            raise ValueError("Drop-in validation changed caller-owned RDFLib input")

    if kind == "time":
        result = invoke()
        oracle(result)
        del result
    return {"oracle": True, "warmup_complete": kind == "time", **measure(invoke, oracle)}


def main(args):
    receipt = json.loads(args.receipt.read_text())
    before = attest(receipt)
    root = verify_sources(receipt)
    spec = CASES[args.case]
    if spec["worker"] == "companions":
        path = root / "benchmarks/companions.py"
        module_spec = importlib.util.spec_from_file_location("original_published_pipeline", path)
        original = importlib.util.module_from_spec(module_spec)
        sys.modules[module_spec.name] = original
        module_spec.loader.exec_module(original)
        backend = {"reference": "reference", "base": "turbo_shared", "head": "turbo_shared"}[
            args.arm
        ]
        result = pipeline(original, spec["operation"], backend, args.kind)
    else:
        if args.oracle is None:
            raise ValueError("The original complete reference report oracle is required")
        matrix = fixture_module(Path(receipt["fixture"]), receipt["fixture_sha256"])
        metadata = json.loads(args.oracle.read_text())
        expected = (
            metadata["conforms"],
            matrix.Graph().parse(args.oracle.with_suffix(".nt"), format="nt"),
            metadata["text"],
        )
        result = drop_in(
            matrix,
            spec["operation"],
            "reference" if args.arm == "reference" else "turbo",
            args.kind,
            expected,
            timed_call,
            lambda case: require_input_identity(metadata, ordered_nt_input(case["data"])),
        )
    verify_sources(receipt)
    if attest(receipt) != before:
        raise ValueError("Installed published worker payload changed")
    print(
        json.dumps(
            {
                "stage": "published",
                "case": args.case,
                "arm": args.arm,
                "kind": args.kind,
                "identity": before,
                **result,
            }
        ),
        flush=True,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument(
        "--case",
        required=True,
        choices=[
            case for case, spec in CASES.items() if spec["worker"] in {"companions", "drop-in"}
        ],
    )
    parser.add_argument("--arm", choices=["reference", "base", "head"], required=True)
    parser.add_argument("--kind", choices=["time", "memory"], required=True)
    parser.add_argument("--oracle", type=Path)
    main(parser.parse_args())
