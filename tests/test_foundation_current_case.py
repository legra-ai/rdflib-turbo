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

HEAD = "9522b11d20907a2dc102bf565fdd99c8692d72ee"
RUN = 49655177762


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
        ("id", 49607040916),
        ("id", 49623661113),
        ("head_sha", "4234eb1401cff76f171000834a6153068824db2c"),
        ("head_sha", "dbf345967e4154bdc0433cf2c36f31d01f05a70b"),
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


@pytest.mark.parametrize("same_tree", [True, False])
def test_current_original_producer_must_match_the_current_tree(tmp_path, monkeypatch, same_tree):
    case = current_case()
    revision = "f" * 40
    (tmp_path / "candidate-inputs.json").write_text(
        json.dumps({"provider_input": {"revision": revision}})
    )
    calls = []

    def run(arguments, *args, **kwargs):
        calls.append(arguments)
        if arguments[-1] == HEAD + "^{tree}":
            return "reviewed-tree"
        if arguments[-1] == revision + "^{tree}":
            return "reviewed-tree" if same_tree else "different-tree"
        if arguments[-1] == "HEAD":
            return revision
        return ""

    monkeypatch.setattr(artifacts, "run", run)
    if same_tree:
        assert artifacts.bind_producer(tmp_path / "checkout", tmp_path, case=case) == revision
    else:
        with pytest.raises(ValueError, match="reviewed source tree"):
            artifacts.bind_producer(tmp_path / "checkout", tmp_path, case=case)
    assert any(arguments[-1] == HEAD + "^{tree}" for arguments in calls)


def test_current_controller_preserves_case_identity_on_preparation_failure(tmp_path, monkeypatch):
    import foundation_upgrade as controller

    case = current_case()
    monkeypatch.setattr(controller, "require_parent_interpreter", lambda: None)
    monkeypatch.setattr(controller, "host_configuration", lambda *args: {"target": "fixture"})
    monkeypatch.setattr(controller, "snapshot", lambda: {"load_average": [0, 0, 0]})
    monkeypatch.setattr(controller.os, "cpu_count", lambda: 2)

    def prepare(output, host, *, case):
        assert case is current_case()
        raise ValueError("controlled preparation failure")

    def finalize(output, state, *args, **kwargs):
        controller.write_json(output / "final.json", state)

    monkeypatch.setattr(controller, "prepare", prepare)
    monkeypatch.setattr(controller, "finalize", finalize)
    output = tmp_path / "comparison"
    with pytest.raises(ValueError, match="controlled preparation failure"):
        controller.compare(output, case=case)
    request = json.loads((output / "request.json").read_text())
    assert request["head"] == HEAD
    assert request["original_run"] == RUN
    assert request["model_cohorts"]["head"]["rdf-reasoning"] == "2.23.5"
    assert json.loads((output / "final.json").read_text())["status"] == "NOT_PASSED"
