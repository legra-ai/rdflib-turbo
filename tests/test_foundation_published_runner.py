"""Exercise the complete retained three-arm protocol without timed children."""

import copy
import gzip
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_published as published
from foundation_cohort_runtime import sha
from foundation_published_worker import SOURCES


@pytest.mark.parametrize("defect", [None, "closure", "provider", "nt-witness", "proof"])
def test_complete_published_protocol_keeps_every_original_packet(tmp_path, defect):
    peer = tmp_path / "peer"
    for name in SOURCES:
        path = peer / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(name)
    hashes = {name: sha(peer / name) for name in SOURCES}
    projects, identities = {}, {}
    for suite in ("shacl", "nt"):
        projects[suite], identities[suite] = {}, {}
        for arm in ("base", "head"):
            identity = {
                "native_path": f"/runtime/{arm}/native.so",
                "native_sha256": arm,
                "payload_sha256": {"sdk": arm},
                "expected_identity": {"engine": arm},
            }
            receipt = tmp_path / f"{suite}-{arm}.json"
            receipt.write_text(
                json.dumps(
                    {
                        "fixture": str(peer / "benchmarks/matrix.py"),
                        "fixture_sha256": hashes["benchmarks/matrix.py"],
                        "published_sources": hashes,
                    }
                )
            )
            projects[suite][arm] = {"project": f"/runtime/{arm}", "receipt": str(receipt)}
            identities[suite][arm] = identity

    class Measurement:
        def __init__(self):
            self.state, self.index, self.calls = {}, 0, []
            self.output = tmp_path / "measurements"
            self.output.mkdir()

        def save(self):
            pass

        def invoke(self, arguments, category, case, arm):
            self.calls.append((arguments, category, case, arm))
            self.index += 1
            role = "base" if arm == "reference" else arm
            identity = identities["shacl"][role]
            value = (
                1_000_000
                if arm == "reference"
                else int(1_000_000 / (published.CASES[case]["speedup"] * 1.02))
            )
            native = (
                {} if arm == "reference" else {identity["native_path"]: identity["native_sha256"]}
            )
            if "--proof" in arguments:
                job = json.loads(arguments[arguments.index("--worker") + 1])
                proof = Path(arguments[arguments.index("--proof") + 1])
                assert not proof.exists()
                packet = {
                    "authority": {"native_sha256": native},
                    "observation": {"before": {"normalize_literals": True}, "error": None},
                }
                if job["kind"] == "sample":
                    packet.update(
                        gate={"status": "equal"},
                        peak_rss_bytes=100000,
                        stages={"total": {"cpu_ns": value, "wall_ns": value}},
                    )
                with gzip.open(proof, "wt") as stream:
                    json.dump(packet, stream)
                packet = {"sha256": "changed" if defect == "proof" else sha(proof)}
            elif "--scope" in arguments:
                assert arguments[arguments.index("--rows") + 1] == "99997"
                packet = {
                    "arm": "python" if arm == "reference" else "candidate",
                    "scope": "default",
                    "encoding": "str",
                    "base_rows": 99997,
                    "total_expected_rows": 100000,
                    "rdflib_version": "7.6.0",
                    "pyoxigraph_loaded": False,
                    "product_native_modules": list(native),
                    "fixture_document_sha256": "b" * 64,
                    "correctness": {
                        "count": 100000,
                        "digest": "changed"
                        if defect == "nt-witness" and arm == "head"
                        else "original",
                    },
                    "serialize_cpu_ns": value,
                    "serialize_wall_ns": value,
                    "process_peak_after_serialize_before_audit_bytes": 100000,
                }
            else:
                kind = arguments[arguments.index("--kind") + 1]
                observation = {
                    "closure": {"ordinary": case, "full": case, "generalized_triples": 1},
                    "report": {"conforms": False, "graph": case, "text": case},
                }
                packet = {
                    "case": case,
                    "arm": arm,
                    "kind": kind,
                    "oracle": True,
                    "warmup_complete": kind == "time",
                    "cpu_ns": value,
                    "wall_ns": value,
                    "peak_bytes": 100000,
                    "worker_records": {"observation": observation},
                    "identity": {
                        "native_sha256": identity["native_sha256"],
                        "native_path": identity["native_path"],
                        "payload_sha256": identity["payload_sha256"],
                        "engine": identity["expected_identity"],
                    },
                }
                if defect == "closure" and arm == "head":
                    observation["closure"]["full"] = "changed"
                if defect == "provider" and arm == "head":
                    packet["identity"]["native_sha256"] = "changed"
            row = {"guard": None, "exit_code": 0, "records": [copy.deepcopy(packet)]}
            self.state[category].append(row)
            return row

    measurement = Measurement()
    inputs = {"peers": {"SHACL_SOURCE": str(peer)}}
    if defect:
        with pytest.raises(ValueError):
            published.run(measurement, projects, inputs, identities)
        assert measurement.state["published_children"] or measurement.state["published_oracles"]
        assert "published_acceptance" not in measurement.state
    else:
        result = published.run(measurement, projects, inputs, identities)
        assert result["status"] == "PASS" and result["protocol_complete"]
        assert len(measurement.state["published_records"]) == 264
        assert len(measurement.state["published_children"]) == 264
        assert len(measurement.state["published_warmups"]) == 9
        assert len(measurement.state["published_oracles"]) == 2
        assert len(measurement.calls) == 275
        retained = copy.deepcopy(measurement.state)
        with pytest.raises(ValueError, match="already started"):
            published.run(measurement, projects, inputs, identities)
        assert measurement.state == retained
        assert len(measurement.calls) == 275
