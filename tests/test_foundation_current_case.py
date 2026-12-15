"""Current acceptance must not open any historical experiment's input guard."""

import copy
import importlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_upgrade_artifacts as artifacts
from foundation_upgrade_inputs import verify_run as historical_run

HEAD = "dbf345967e4154bdc0433cf2c36f31d01f05a70b"
RUN = 49607040916


def current_case():
    return importlib.import_module("foundation_current_inputs").CASE


def producer():
    return {
        "id": RUN,
        "head_sha": HEAD,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }


def test_historical_guard_stays_closed_to_current_inputs():
    with pytest.raises(ValueError):
        historical_run(producer())


def test_current_case_requires_its_own_successful_original_run():
    case = current_case()
    case.verify_run(producer())
    for key, value in [
        ("id", RUN - 1),
        ("head_sha", "01ee592f64195dca39dcd895cb2b69357d45a389"),
        ("status", "in_progress"),
        ("conclusion", "failure"),
        ("event", "workflow_dispatch"),
        ("head_repository", {"full_name": "someone/fork"}),
    ]:
        with pytest.raises(ValueError):
            case.verify_run({**producer(), key: value})


def test_current_case_cannot_mutate_the_historical_declaration():
    from foundation_upgrade_inputs import COHORTS

    before = copy.deepcopy(COHORTS)
    case = current_case()
    assert case.cohorts["head"]["datalog-structural-model"] == "3.2.42"
    assert case.cohorts["head"]["rdf-reasoning"] == "2.23.5"
    assert case.cohorts["head"]["rdf-structural-model"] == "0.7.31"
    assert case.cohorts["head"]["inference-engine"] == "0.1.1"
    assert case.cohorts["head"]["xsd-datatypes"] == "0.1.0-alpha.4"
    with pytest.raises(TypeError):
        case.cohorts["head"]["datalog-structural-model"] = "0.0.0"
    assert COHORTS == before


def test_pending_current_run_fails_before_creating_outputs(tmp_path, monkeypatch):
    case = current_case()
    calls = []

    def run(arguments, *args, **kwargs):
        calls.append(arguments)
        return json.dumps({**producer(), "status": "in_progress", "conclusion": None})

    monkeypatch.setattr(artifacts, "run", run)
    output = tmp_path / "originals"
    with pytest.raises(ValueError, match="successful"):
        artifacts.prepare(output, {"target": "fixture"}, case=case)
    assert not output.exists()
    assert calls == [["gh", "api", f"repos/legra-ai/rdflib-turbo/actions/runs/{RUN}"]]


def test_current_case_has_exact_models_and_rejects_other_arms():
    case = current_case()
    locks = {
        arm: {
            "package": [
                {
                    "name": name,
                    "version": version,
                    "source": "registry+https://github.com/rust-lang/crates.io-index",
                    "checksum": "a" * 64,
                }
                for name, version in models.items()
            ]
        }
        for arm, models in case.cohorts.items()
    }
    case.verify_models(locks)
    for defect in ("old-datalog", "duplicate", "extra-role"):
        changed = copy.deepcopy(locks)
        if defect == "old-datalog":
            next(
                row
                for row in changed["head"]["package"]
                if row["name"] == "datalog-structural-model"
            )["version"] = "3.2.41"
        elif defect == "duplicate":
            changed["head"]["package"].append(copy.deepcopy(changed["head"]["package"][0]))
        else:
            changed["other"] = changed["head"]
        with pytest.raises(ValueError):
            case.verify_models(changed)
