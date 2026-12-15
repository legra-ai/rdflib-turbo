"""Published timings require complete observations and the original provider."""

import copy
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_published_packets as packets

IDENTITY = {
    "native_sha256": "a" * 64,
    "native_path": "/runtime/native.so",
    "payload_sha256": {"sdk": "b" * 64},
    "expected_identity": {"engine": "original"},
}


def worker_packet(arm):
    observation = {
        "closure": {"ordinary": "rdf", "full": "all", "generalized_triples": 1},
        "report": {"conforms": False, "graph": "all", "text": "all"},
    }
    return {
        "case": "shared-rdfs-10000",
        "arm": arm,
        "kind": "time",
        "cpu_ns": 10,
        "wall_ns": 20,
        "peak_bytes": 30,
        "warmup_complete": True,
        "identity": {
            "native_sha256": IDENTITY["native_sha256"],
            "native_path": IDENTITY["native_path"],
            "payload_sha256": IDENTITY["payload_sha256"],
            "engine": IDENTITY["expected_identity"],
        },
        "worker_records": {"observation": observation},
    }


@pytest.mark.parametrize("defect", [None, "closure", "text", "native", "engine", "payload", "kind"])
def test_pipeline_packets_cannot_reduce_the_complete_reference_contract(defect):
    reference = worker_packet("reference")["worker_records"]["observation"]
    raw = worker_packet("head")
    if defect == "closure":
        raw["worker_records"]["observation"]["closure"]["full"] = "changed"
    elif defect == "text":
        raw["worker_records"]["observation"]["report"]["text"] = "changed"
    elif defect == "native":
        raw["identity"]["native_sha256"] = "c" * 64
    elif defect == "engine":
        raw["identity"]["engine"] = {"engine": "changed"}
    elif defect == "payload":
        raw["identity"]["payload_sha256"] = {}
    elif defect == "kind":
        raw["kind"] = "memory"
    if defect:
        with pytest.raises(ValueError):
            packets.original(raw, "shared-rdfs-10000", "time", "head", IDENTITY, reference)
    else:
        row, observed = packets.original(
            raw, "shared-rdfs-10000", "time", "head", IDENTITY, reference
        )
        assert row["oracle"] is True and observed == reference


@pytest.mark.parametrize("arm", ["reference", "base", "head"])
def test_matched_requires_the_declared_provider_or_no_native_reference(arm):
    natives = {} if arm == "reference" else {IDENTITY["native_path"]: IDENTITY["native_sha256"]}
    raw = {
        "gate": {"status": "equal"},
        "authority": {"native_sha256": natives},
        "stages": {"total": {"cpu_ns": 10, "wall_ns": 20}},
        "peak_rss_bytes": 30,
    }
    assert packets.matched(raw, arm, IDENTITY)["oracle"] is True
    changed = copy.deepcopy(raw)
    changed["authority"]["native_sha256"] = {"/unexpected/native.so": "c" * 64}
    with pytest.raises(ValueError):
        packets.matched(changed, arm, IDENTITY)


@pytest.mark.parametrize("arm", ["reference", "base", "head"])
def test_nt_keeps_the_exact_fixture_witness_across_all_arms(arm):
    raw = {
        "arm": "python" if arm == "reference" else "candidate",
        "scope": "default",
        "encoding": "str",
        "base_rows": 99997,
        "total_expected_rows": 100000,
        "rdflib_version": "7.6.0",
        "pyoxigraph_loaded": False,
        "product_native_modules": [] if arm == "reference" else [IDENTITY["native_path"]],
        "correctness": {"count": 100000, "full": "witness"},
        "fixture_document_sha256": "b" * 64,
        "serialize_cpu_ns": 10,
        "serialize_wall_ns": 20,
        "process_peak_after_serialize_before_audit_bytes": 30,
    }
    row, witness = packets.nt(raw, arm, IDENTITY, None)
    assert row["oracle"] is True
    packets.nt(raw, arm, IDENTITY, witness)
    changed = copy.deepcopy(raw)
    changed["correctness"]["full"] = "changed"
    with pytest.raises(ValueError):
        packets.nt(changed, arm, IDENTITY, witness)
