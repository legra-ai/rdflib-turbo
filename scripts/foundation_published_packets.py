"""Admit original worker packets before computing published speedup budgets."""

import re
from pathlib import Path

from foundation_published_acceptance import CASES


def positive(values):
    if any(type(value) is not int or value <= 0 for value in values):
        raise ValueError("Published worker counters must be positive integers")


def original(packet, case, kind, arm, identity, reference):
    expected = {
        "native_sha256": identity["native_sha256"],
        "payload_sha256": identity["payload_sha256"],
        "engine": identity["expected_identity"],
    }
    actual = packet["identity"]
    if (
        (packet["case"], packet["kind"], packet["arm"]) != (case, kind, arm)
        or any(actual.get(key) != value for key, value in expected.items())
        or Path(actual["native_path"]).resolve() != Path(identity["native_path"]).resolve()
        or packet["warmup_complete"] is not (kind == "time")
    ):
        raise ValueError("Published worker identity or declared operation differs")
    positive([packet["peak_bytes"]])
    if kind == "time":
        positive([packet["cpu_ns"], packet["wall_ns"]])
    if CASES[case]["worker"] == "companions":
        observation = packet["worker_records"]["observation"]
        if (
            not {"ordinary", "full", "generalized_triples"}.issubset(observation["closure"])
            or not {"conforms", "graph", "text"}.issubset(observation["report"])
            or (reference is None and arm != "reference")
            or (reference is not None and observation != reference)
        ):
            raise ValueError("Complete reference closure, report graph and text must agree")
        reference = observation
    elif packet.get("oracle") is not True:
        raise ValueError("Complete original drop-in report comparison did not pass")
    row = {key: packet[key] for key in ("cpu_ns", "wall_ns", "peak_bytes", "warmup_complete")}
    return {**row, "oracle": True, "guard": None}, reference


def matched(packet, arm, identity):
    expected = {} if arm == "reference" else {identity["native_path"]: identity["native_sha256"]}
    if packet["gate"]["status"] != "equal" or packet["authority"]["native_sha256"] != expected:
        raise ValueError("Matched complete oracle or original native provider differs")
    total = packet["stages"]["total"]
    positive([total["cpu_ns"], total["wall_ns"], packet["peak_rss_bytes"]])
    return {
        **total,
        "peak_bytes": packet["peak_rss_bytes"],
        "oracle": True,
        "warmup_complete": True,
        "guard": None,
    }


def nt(packet, arm, identity, reference):
    expected = {
        "arm": "python" if arm == "reference" else "candidate",
        "scope": "default",
        "encoding": "str",
        "base_rows": 99997,
        "total_expected_rows": 100000,
        "rdflib_version": "7.6.0",
        "pyoxigraph_loaded": False,
        "product_native_modules": [] if arm == "reference" else [identity["native_path"]],
    }
    witness = {key: packet[key] for key in ("fixture_document_sha256", "correctness")}
    if (
        any(packet.get(key) != value for key, value in expected.items())
        or packet["correctness"]["count"] != 100000
        or re.fullmatch(r"[0-9a-f]{64}", packet["fixture_document_sha256"]) is None
        or (reference is not None and witness != reference)
    ):
        raise ValueError("N-Triples exact fixture, lexical witness or original provider differs")
    cpu, wall = packet["serialize_cpu_ns"], packet["serialize_wall_ns"]
    peak = packet["process_peak_after_serialize_before_audit_bytes"]
    positive([cpu, wall, peak])
    return {
        "cpu_ns": cpu,
        "wall_ns": wall,
        "peak_bytes": peak,
        "oracle": True,
        "warmup_complete": True,
        "guard": None,
    }, witness
