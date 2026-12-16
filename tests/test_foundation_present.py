"""Current-main acceptance must not reuse historical provider identities."""

import importlib
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


def test_present_case_names_the_actual_main_and_candidate():
    module = importlib.import_module("foundation_present_inputs")
    case = module.CASE
    assert case.base == "62c72f63f76f1117dcc932ff084cd0c7d67d4fdf"
    assert case.head == "8ce90290ed82d1d94e29aff529883aee29b95974"
    assert case.run == 49738977074
    assert dict(case.versions) == {"base": "0.2.2", "head": "0.2.2"}
    assert case.cohorts["base"]["datalog-structural-model"] == "3.2.42"
    assert case.cohorts["head"]["datalog-structural-model"] == "3.2.43"
    assert case.cohorts["base"]["inference-engine"] == "0.1.2"
    assert case.cohorts["head"]["inference-engine"] == "0.1.3"
    assert module.RANGES["base"] == module.RANGES["head"]
    historical = importlib.import_module("foundation_final_inputs").CASE
    assert historical.base != case.base and historical.head != case.head


def test_present_case_rejects_pending_and_unrelated_producers():
    case = importlib.import_module("foundation_present_inputs").CASE
    record = {
        "id": case.run,
        "head_sha": case.head,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }
    case.verify_run(record)
    for change in (
        {"status": "in_progress", "conclusion": None},
        {"conclusion": "failure"},
        {"id": 49705765865},
        {"head_sha": case.base},
    ):
        with pytest.raises(ValueError):
            case.verify_run({**record, **change})


def test_present_case_retains_inactive_extra_and_peer_guards(tmp_path):
    from tests.test_foundation_current_runtime import runtime_pair

    module = importlib.import_module("foundation_present_inputs")
    locks, receipts = runtime_pair(tmp_path, case=module.CASE, ranges=module.RANGES)
    for lock in locks.values():
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        owner["dependencies"] = [{"name": "rdflib-turbo"}]
    module.CASE.verify_runtimes(locks, receipts)
    owner["dependencies"][0]["extras"] = ["test"]
    with pytest.raises(ValueError):
        module.CASE.verify_runtimes(locks, receipts)
