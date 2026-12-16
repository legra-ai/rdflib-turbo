"""Run published-upgrade acceptance on its own artifact-only CI host."""

import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]


def workflow():
    # BaseLoader preserves GitHub's YAML 1.2 `on` key with PyYAML's parser.
    return yaml.load((ROOT / ".github/workflows/ci.yml").read_text(), Loader=yaml.BaseLoader)


def test_upgrade_measurement_is_manual_isolated_and_keeps_complete_evidence():
    document = workflow()
    selection = document["on"]["workflow_dispatch"]["inputs"]["foundation-upgrade-comparison"]
    assert selection["type"] == "boolean" and selection["default"] == "false"
    job = document["jobs"]["foundation-upgrade-comparison"]
    assert job["if"] == (
        "github.event_name == 'workflow_dispatch' && inputs['foundation-upgrade-comparison'] "
        "&& !inputs['foundation-current-comparison'] && !inputs['foundation-phase-attribution']"
        " && !inputs['foundation-floor-attribution']"
    )
    assert job["runs-on"] == "macos-15"
    assert job["permissions"] == {"contents": "read", "actions": "read"}
    text = str(job)
    assert "python -B scripts/foundation_upgrade.py" in text
    assert "--python 3.13.18" in text
    assert all(command not in text for command in ("cargo build", "uv build", "uv publish"))
    uploads = [step for step in job["steps"] if "upload-artifact" in step.get("uses", "")]
    assert len(uploads) == 1 and uploads[0]["if"] == "always()"
    evidence = uploads[0]["with"]
    assert evidence["include-hidden-files"] == "true"
    assert "github.run_id" in evidence["name"] and "github.run_attempt" in evidence["name"]
    for required in (
        "context-",
        "request.json",
        "originals/",
        "authority/",
        "runtime-inputs/",
        "measurements/",
    ):
        assert required in evidence["path"]


def test_upgrade_selection_excludes_publication_and_historical_measurements():
    jobs = workflow()["jobs"]
    for name in (
        "plan",
        "approve-release",
        "prepare",
        "test",
        "inference-comparison",
        "foundation-cohort-comparison",
    ):
        assert "!inputs['foundation-upgrade-comparison']" in jobs[name]["if"]
    validation = jobs["foundation-upgrade-comparison"]["steps"][0]
    assert "Select only the published-upgrade comparison" in validation["run"]
    assert "inference-comparison" in validation["run"]
    assert "foundation-cohort-comparison" in validation["run"]


def test_download_steps_do_not_use_the_upload_only_hidden_file_setting():
    downloads = [
        step
        for job in workflow()["jobs"].values()
        for step in job.get("steps", [])
        if step.get("uses", "").startswith("actions/download-artifact@")
    ]
    assert downloads
    for step in downloads:
        assert "include-hidden-files" not in step.get("with", {})


def workflow_bash():
    if sys.platform == "win32":
        # PATH can resolve bash.exe to WSL; this test needs Git for Windows' shell.
        git_exec = Path(subprocess.check_output(["git", "--exec-path"], text=True).strip())
        executable = git_exec.parents[2] / "bin" / "bash.exe"
        if not executable.is_file():
            raise RuntimeError(f"Git for Windows Bash is required: {executable}")
        return str(executable)
    executable = shutil.which("bash")
    if executable is None:
        raise RuntimeError("Bash is required for the actual workflow selection script")
    return executable


@pytest.mark.parametrize(
    "other_mode",
    [None, "inference-comparison", "foundation-cohort-comparison", "foundation-current-comparison"],
)
def test_actual_selection_script_rejects_mixed_modes_and_always_retains_context(
    tmp_path, other_mode
):
    selected = {
        "foundation-upgrade-comparison": True,
        "foundation-current-comparison": False,
        "inference-comparison": False,
        "foundation-cohort-comparison": False,
    }
    if other_mode is not None:
        selected[other_mode] = True
    script = workflow()["jobs"]["foundation-upgrade-comparison"]["steps"][0]["run"]
    # Exercise the job's control flow with the selected test interpreter on every OS.
    script = script.replace("python3 -", f"{shlex.quote(Path(sys.executable).as_posix())} -")
    script_path = tmp_path / "selection.sh"
    script_path.write_text(script, encoding="utf-8", newline="\n")
    bash = workflow_bash()
    subprocess.run([bash, "-n", script_path.as_posix()], check=True)
    environment = {
        **os.environ,
        "RUNNER_TEMP": str(tmp_path),
        "GITHUB_SHA": "a" * 40,
        "GITHUB_REPOSITORY": "legra-ai/rdflib-turbo",
        "GITHUB_RUN_ID": "123",
        "GITHUB_RUN_ATTEMPT": "2",
        "COMPARISON_SELECTION": json.dumps(selected),
    }
    result = subprocess.run(
        [bash, script_path.as_posix()], text=True, capture_output=True, env=environment
    )
    assert (result.returncode == 0) is (other_mode is None), result.stderr
    context = json.loads((tmp_path / "foundation-upgrade-context-123-2.json").read_text())
    assert context["selection"] == selected
    assert context["harness_revision"] == "a" * 40


def test_windows_selects_git_bash_instead_of_the_path_wsl_launcher(monkeypatch):
    executable = Path("C:/Program Files/Git/bin/bash.exe")
    monkeypatch.setattr(sys, "platform", "win32")
    monkeypatch.setattr(
        subprocess,
        "check_output",
        lambda *args, **kwargs: "C:/Program Files/Git/mingw64/libexec/git-core\n",
    )
    monkeypatch.setattr(Path, "is_file", lambda path: path == executable)
    assert workflow_bash() == str(executable)


def test_missing_git_bash_fails_explicitly(monkeypatch):
    monkeypatch.setattr(sys, "platform", "win32")
    monkeypatch.setattr(
        subprocess,
        "check_output",
        lambda *args, **kwargs: "C:/Program Files/Git/mingw64/libexec/git-core\n",
    )
    monkeypatch.setattr(Path, "is_file", lambda path: False)
    with pytest.raises(RuntimeError, match="Git for Windows Bash"):
        workflow_bash()
