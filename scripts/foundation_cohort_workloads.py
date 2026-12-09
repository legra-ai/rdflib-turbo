"""Reuse original matched-Graph and N-Triples workers without weakening checks."""

import gzip
import importlib.util
import json

from foundation_cohort_measure import ROOT, schedule
from foundation_cohort_runtime import command, sha


def matched_record(value, native_sha):
    if value["gate"]["status"] != "equal" or list(value["authority"]["native_sha256"].values()) != [
        native_sha
    ]:
        raise ValueError("Matched postconditions or sole original native provider differ")
    return {
        "stage": "measured",
        "oracle": True,
        **value["stages"]["total"],
        "peak_bytes": value["peak_rss_bytes"],
    }


def nt_record(value, expected):
    required = {
        "scope": "default",
        "encoding": "str",
        "base_rows": 99997,
        "total_expected_rows": 100000,
        "rdflib_version": "7.6.0",
        "pyoxigraph_loaded": False,
    }
    if (
        any(value[key] != required_value for key, required_value in required.items())
        or len(value["product_native_modules"]) != 1
        or value["correctness"]["count"] != 100000
    ):
        raise ValueError("N-Triples worker did not complete the fixed native workload")
    witness = {key: value[key] for key in ("fixture_document_sha256", "correctness")}
    if expected is not None and witness != expected:
        raise ValueError("N-Triples input or complete worker witness differs across arms")
    return {
        "stage": "measured",
        "oracle": True,
        "cpu_ns": value["serialize_cpu_ns"],
        "wall_ns": value["serialize_wall_ns"],
        "peak_bytes": value["process_peak_after_serialize_before_audit_bytes"],
    }, witness


def nt(measurement, projects):
    name = "nt-100000-default-str"
    expected = None
    for category, arms in (("warmups", ("base", "head")), ("samples", schedule(name))):
        for arm in arms:
            args = command(
                projects["nt"][arm]["project"],
                ROOT / "benchmark_nt.py",
                "--arm",
                "prior" if arm == "base" else "candidate",
                "--scope",
                "default",
                "--encoding",
                "str",
                "--rows",
                99997,
            )
            row = measurement.invoke(args, category, name, arm)
            if len(row["records"]) != 1:
                raise ValueError("Expected exactly one complete N-Triples worker record")
            record, expected = nt_record(row["records"][0], expected)
            row["worker_records"], row["records"] = row["records"], [record]
            measurement.save()


def read_proof(path):
    with gzip.open(path, "rt", encoding="utf-8") as stream:
        return json.load(stream)


def matched(measurement, projects, peer_source, attestations):
    driver = peer_source / "benchmarks/matched_graph_driver.py"
    worker = driver.with_name("matched_graph_worker.py")
    spec = importlib.util.spec_from_file_location("frozen_matched_contract", worker)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)

    def invoke(arm, job, category, name):
        proof = measurement.output / f"matched-proof-{measurement.index:03d}.json.gz"
        args = command(
            projects["shacl"][arm]["project"], driver, "--worker", json.dumps(job), "--proof", proof
        )
        row = measurement.invoke(args, category, name, arm)
        if len(row["records"]) != 1 or row["records"][0]["sha256"] != sha(proof):
            raise ValueError("Matched worker proof hash differs from its retained output")
        return row, read_proof(proof), proof

    for profile in ("literal-reflexivity", "literal-type"):
        name = f"matched-1000-{profile}"
        oracles = {}
        diagnostics = {}
        for normalize in (False, True):
            common = {
                "kind": "correctness",
                "width": 1000,
                "profile": profile,
                "normalize": normalize,
            }
            _, reference, _ = invoke("base", {**common, "backend": "reference"}, "oracles", name)
            for arm in ("base", "head"):
                _, value, proof = invoke(arm, {**common, "backend": "turbo"}, "oracles", name)
                if list(value["authority"]["native_sha256"].values()) != [
                    attestations[arm]["native_sha256"]
                ]:
                    raise ValueError("Matched correctness used a different native provider")
                gate = module.SAMPLER.CONTRACT.comparison(
                    reference["observation"], value["observation"]
                )
                diagnostics[f"{normalize}-{arm}"] = gate
                if gate["status"] == "error" or (normalize and gate["status"] != "equal"):
                    raise ValueError("Matched complete normal-policy reference comparison failed")
                if normalize:
                    oracles[arm] = proof
        measurement.state.setdefault("matched_diagnostics", {})[name] = diagnostics
        measurement.save()
        for category, arms in (("warmups", ("base", "head")), ("samples", schedule(name))):
            for arm in arms:
                job = {
                    "kind": "sample",
                    "backend": "turbo",
                    "width": 1000,
                    "profile": profile,
                    "oracle": str(oracles[arm]),
                }
                row, value, _ = invoke(arm, job, category, name)
                row["worker_records"], row["records"] = (
                    row["records"],
                    [matched_record(value, attestations[arm]["native_sha256"])],
                )
                measurement.save()
