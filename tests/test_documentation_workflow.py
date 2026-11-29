"""Documentation publication must not wait for package builds or invent coverage."""

import importlib.util
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]


def snapshot():
    spec = importlib.util.spec_from_file_location(
        "coverage_snapshot", ROOT / "scripts/coverage_snapshot.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(identifier, **changes):
    return {
        "id": identifier,
        "event": "push",
        "head_branch": "main",
        "conclusion": "success",
        **changes,
    }


def test_snapshot_accepts_only_successful_main_package_runs():
    candidates = [
        run(5, conclusion="failure"),
        run(4, event="pull_request"),
        run(3, event="workflow_dispatch"),
        run(2, head_branch="feature"),
        run(1),
    ]
    assert snapshot().select(candidates) == 1
    with pytest.raises(ValueError, match="successful main"):
        snapshot().select(candidates[:-1])


def test_docs_deployment_is_independent_and_coverage_refreshes_after_ci():
    workflow = yaml.safe_load((ROOT / ".github/workflows/documentation.yml").read_text())
    events = workflow.get("on", workflow.get(True))
    assert events["push"]["branches"] == ["main"]
    assert events["workflow_run"] == {"workflows": ["Tests and wheels"], "types": ["completed"]}
    assert "needs" not in workflow["jobs"]["build"]
    assert workflow["jobs"]["deploy"]["needs"] == "site"
    assert workflow["jobs"]["site"]["needs"] == "build"
    assert "actions/deploy-pages@" in str(workflow["jobs"]["deploy"])
    assert "actions/deploy-pages@" not in (ROOT / ".github/workflows/ci.yml").read_text()
