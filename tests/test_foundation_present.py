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
    assert case.head == "c8d7bcb9923b9a62d4f4ae9218f93d714eef0687"
    assert case.run == 49778696461
    assert dict(case.versions) == {"base": "0.2.2", "head": "0.2.2"}
    assert case.cohorts["base"]["datalog-structural-model"] == "3.2.42"
    assert case.cohorts["head"]["datalog-structural-model"] == "3.2.45"
    assert case.cohorts["base"]["inference-engine"] == "0.1.2"
    assert case.cohorts["head"]["inference-engine"] == "0.1.3"
    assert case.cohorts["head"]["xsd-datatypes"] == "0.1.0-alpha.5"
    assert case.cohorts["head"]["rdf-reasoning"] == "2.23.11"
    assert case.cohorts["base"]["rdf-structural-model"] == "0.7.31"
    assert case.cohorts["head"]["rdf-structural-model"] == "0.7.32"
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


def test_workflow_explicitly_selects_current_main_or_historical_case():
    from tests.test_foundation_upgrade_workflow import workflow

    document = workflow()
    choice = document["on"]["workflow_dispatch"]["inputs"]["foundation-current-case"]
    assert choice == {
        "description": "Closed input pair for the current comparison job",
        "type": "choice",
        "options": ["current-main", "historical"],
        "default": "current-main",
    }
    job = document["jobs"]["foundation-current-comparison"]
    measurement = next(step for step in job["steps"] if step.get("name", "").startswith("Measure"))
    assert measurement["env"]["COMPARISON_CASE"] == "${{ inputs['foundation-current-case'] }}"
    assert "scripts/foundation_present.py" in measurement["run"]
    assert "scripts/foundation_final.py" in measurement["run"]
    assert "Unknown closed foundation case" in measurement["run"]


def test_present_entry_point_keeps_the_existing_measurement_protocol(tmp_path, monkeypatch):
    import runpy

    import foundation_final_peers
    import foundation_upgrade

    observed = []
    monkeypatch.setattr(
        foundation_upgrade, "compare", lambda *args, **kwargs: observed.append((args, kwargs))
    )
    monkeypatch.setattr(sys, "argv", ["foundation_present.py", "--output", str(tmp_path)])
    runpy.run_path(
        str(Path(__file__).resolve().parents[1] / "scripts/foundation_present.py"),
        run_name="__main__",
    )
    assert observed == [
        (
            (tmp_path.resolve(),),
            {
                "case": importlib.import_module("foundation_present_inputs").CASE,
                "peer_preparer": foundation_final_peers.prepare,
            },
        )
    ]


@pytest.mark.parametrize(
    ("selection", "entry"),
    [
        ("current-main", "foundation_present.py"),
        ("historical", "foundation_final.py"),
        ("unknown", None),
    ],
)
def test_actual_workflow_case_selection_fails_closed(tmp_path, selection, entry):
    import os
    import subprocess

    from tests.test_foundation_upgrade_workflow import workflow, workflow_bash

    job = workflow()["jobs"]["foundation-current-comparison"]
    measurement = next(step for step in job["steps"] if step.get("name", "").startswith("Measure"))
    script = 'uv() { printf "%s\\n" "$@"; }\n' + measurement["run"]
    result = subprocess.run(
        [workflow_bash(), "-c", script],
        env={
            **os.environ,
            "COMPARISON_CASE": selection,
            "RUNNER_TEMP": str(tmp_path),
            "GITHUB_RUN_ID": "123",
            "GITHUB_RUN_ATTEMPT": "1",
        },
        capture_output=True,
        text=True,
    )
    if entry is None:
        assert result.returncode == 1
        assert "Unknown closed foundation case" in result.stderr
        assert result.stdout == ""
    else:
        assert result.returncode == 0, result.stderr
        assert f"scripts/{entry}" in result.stdout.splitlines()
        # Bash joins RUNNER_TEMP with "/" on every platform, including Windows.
        assert f"{tmp_path}/foundation-current-123-1" in result.stdout.splitlines()
