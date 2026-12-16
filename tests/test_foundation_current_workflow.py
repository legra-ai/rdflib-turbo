"""Current acceptance runs alone and preserves rejected selections as evidence."""

import json
import os
import shlex
import subprocess
import sys
from pathlib import Path

import pytest

from tests.test_foundation_upgrade_workflow import workflow, workflow_bash

MODE = "foundation-current-comparison"
HISTORICAL = (
    "foundation-upgrade-comparison",
    "foundation-cohort-comparison",
    "inference-comparison",
)


def test_current_case_has_an_isolated_artifact_only_dispatch():
    document = workflow()
    assert document["on"]["workflow_dispatch"]["inputs"][MODE] == {
        "description": "Measure the current closed upgrade case using original artifacts only",
        "type": "boolean",
        "default": "false",
    }
    job = document["jobs"][MODE]
    assert job["if"] == (
        f"github.event_name == 'workflow_dispatch' && inputs['{MODE}']"
        " && !inputs['foundation-phase-attribution']"
        " && !inputs['foundation-floor-attribution']"
    )
    assert job["runs-on"] == "ubuntu-24.04"
    assert job["permissions"] == {"contents": "read", "actions": "read"}
    text = str(job)
    assert "python -B scripts/foundation_final.py" in text
    assert "--python 3.13.18" in text
    assert all(command not in text for command in ("cargo build", "uv build", "uv publish"))
    (upload,) = [step for step in job["steps"] if "upload-artifact" in step.get("uses", "")]
    assert upload["if"] == "always()"
    assert upload["with"]["include-hidden-files"] == "true"
    assert "github.run_id" in upload["with"]["name"]
    assert "github.run_attempt" in upload["with"]["name"]
    for path in (
        "context-",
        "request.json",
        "originals/",
        "authority/",
        "runtime-inputs/",
        "measurements/",
    ):
        assert path in upload["with"]["path"]


def test_current_dispatch_excludes_release_and_all_historical_jobs():
    jobs = workflow()["jobs"]
    for name in ("plan", "approve-release", "prepare", "test", *HISTORICAL):
        assert f"!inputs['{MODE}']" in jobs[name]["if"]


@pytest.mark.parametrize("other", [None, *HISTORICAL])
def test_current_selection_script_rejects_mixed_modes_and_retains_context(tmp_path, other):
    selected = {name: False for name in (MODE, *HISTORICAL)}
    selected[MODE] = True
    if other:
        selected[other] = True
    script = workflow()["jobs"][MODE]["steps"][0]["run"]
    script = script.replace("python3 -", f"{shlex.quote(Path(sys.executable).as_posix())} -")
    path = tmp_path / "selection.sh"
    path.write_text(script, encoding="utf-8", newline="\n")
    shell = workflow_bash()
    subprocess.run([shell, "-n", path.as_posix()], check=True)
    result = subprocess.run(
        [shell, path.as_posix()],
        text=True,
        capture_output=True,
        env={
            **os.environ,
            "RUNNER_TEMP": str(tmp_path),
            "GITHUB_SHA": "a" * 40,
            "GITHUB_REPOSITORY": "legra-ai/rdflib-turbo",
            "GITHUB_RUN_ID": "123",
            "GITHUB_RUN_ATTEMPT": "2",
            "COMPARISON_SELECTION": json.dumps(selected),
        },
    )
    assert (result.returncode == 0) is (other is None), result.stderr
    context = json.loads((tmp_path / "foundation-current-context-123-2.json").read_text())
    assert context["selection"] == selected
    assert context["harness_revision"] == "a" * 40
