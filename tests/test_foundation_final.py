"""The final candidate has its own exact, inactive-extra input boundary."""

import copy
import hashlib
import importlib
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


def test_final_case_is_distinct_and_refuses_unfinished_producers():
    final = importlib.import_module("foundation_final_inputs").CASE
    previous = importlib.import_module("foundation_current_inputs").CASE
    assert final.head == "36b94d84861f78ce6822297c0774a2fbe6051207"
    assert final.run == 49705765865
    assert dict(final.versions) == {"base": "0.2.0a71", "head": "0.2.2"}
    assert previous.head == "9522b11d20907a2dc102bf565fdd99c8692d72ee"
    record = {
        "id": final.run,
        "head_sha": final.head,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }
    final.verify_run(record)
    for status, conclusion in [("in_progress", None), ("completed", "failure")]:
        with pytest.raises(ValueError):
            final.verify_run({**record, "status": status, "conclusion": conclusion})


def final_runtime(tmp_path):
    from tests.test_foundation_current_runtime import runtime_pair

    module = importlib.import_module("foundation_final_inputs")
    locks, receipts = runtime_pair(tmp_path, case=module.CASE, ranges=module.RANGES)
    for lock in locks.values():
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        owner["dependencies"] = [{"name": "rdflib-turbo"}]
    return module, (locks, receipts)


def test_final_inactive_declarations_preserve_exact_frozen_peers(tmp_path):
    module, (locks, receipts) = final_runtime(tmp_path)
    before = copy.deepcopy(locks)
    module.CASE.verify_runtimes(locks, receipts)
    assert locks == before
    previous = importlib.import_module("foundation_current_inputs").CASE
    with pytest.raises(ValueError):
        previous.verify_runtimes(locks, receipts)


@pytest.mark.parametrize("defect", ["shacl-extra", "nt-extra", "range", "peer", "registry"])
def test_final_declarations_cannot_hide_activation_or_runtime_drift(tmp_path, defect):
    module, (locks, receipts) = final_runtime(tmp_path)
    if defect.endswith("extra"):
        for lock in locks.values():
            owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
            owner["metadata"]["requires-dist"][0]["extras"] = ["test"]
            if defect == "nt-extra":
                owner["name"] = "foundation-nt-runtime"
                lock["package"] = [
                    r for r in lock["package"] if r["name"] not in {"owlrl-turbo", "pyshacl-turbo"}
                ]
    elif defect == "range":
        locks["head"]["package"][0]["metadata"]["requires-dist"][0]["specifier"] = ">=0.2.0a13,<0.3"
    elif defect == "peer":
        for lock in locks.values():
            lock["package"][1]["version"] = "0.2.0a14"
    else:
        locks["head"]["package"][3]["version"] = "7.7.0"
    with pytest.raises(ValueError):
        module.CASE.verify_runtimes(locks, receipts)


def test_current_dispatch_selects_new_explicit_controller_without_rewriting_old_case():
    from tests.test_foundation_upgrade_workflow import workflow

    job = workflow()["jobs"]["foundation-current-comparison"]
    assert "python -B scripts/foundation_final.py" in str(job)


def test_final_cohort_matches_the_actual_candidate_lock():
    import tomllib

    case = importlib.import_module("foundation_final_inputs").CASE
    authority = Path(__file__).parent / "fixtures/foundation-final" / case.head / "Cargo.lock"
    raw = authority.read_bytes()
    assert hashlib.sha256(raw).hexdigest() == (
        "4ffac6cd6155c5824a841c04364ab793daebf654dde81a97dc14eb43df569f83"
    )
    rows = tomllib.loads(raw.decode())["package"]
    for name, version in case.cohorts["head"].items():
        assert [row["version"] for row in rows if row["name"] == name] == [version]


@pytest.mark.parametrize("defect", ["extra", "missing", "duplicate"])
def test_resolved_provider_edges_cannot_contradict_inactive_metadata(tmp_path, defect):
    module, (locks, receipts) = final_runtime(tmp_path)
    for lock in locks.values():
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        if defect == "extra":
            owner["dependencies"][0]["extra"] = ["test"]
        elif defect == "missing":
            owner["dependencies"].clear()
        else:
            owner["dependencies"].append({"name": "rdflib-turbo"})
    with pytest.raises(ValueError, match="inactive"):
        module.CASE.verify_runtimes(locks, receipts)


def test_final_nt_runtime_retains_its_absent_peer_profile(tmp_path):
    module, (locks, receipts) = final_runtime(tmp_path)
    for lock in locks.values():
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        owner["name"] = "foundation-nt-runtime"
        lock["package"] = [
            row for row in lock["package"] if row["name"] not in {"owlrl-turbo", "pyshacl-turbo"}
        ]
    module.CASE.verify_runtimes(locks, receipts)
