"""Profiles cannot substitute for the retained acceptance experiment."""

import importlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


def test_profile_command_preserves_original_worker_guards(tmp_path):
    module = importlib.import_module("foundation_attribution")
    entry = {"project": "/original/runtime", "receipt": "/original/receipt.json"}
    command = module.invocation(entry, "validate", tmp_path / "oracle.json", tmp_path / "p")
    assert command[:10] == [
        "uv",
        "run",
        "--project",
        entry["project"],
        "--python",
        "3.13.18",
        "--locked",
        "python",
        "-I",
        "-B",
    ]
    assert command[10:14] == ["-m", "cProfile", "-o", str(tmp_path / "p")]
    assert Path(command[14]).name == "shacl_comparison_worker.py"
    assert command[15:] == [
        "--receipt",
        entry["receipt"],
        "--kind",
        "shapes",
        "--nodes",
        "1000",
        "--shapes",
        "10",
        "--phase",
        "validate",
        "--oracle",
        str(tmp_path / "oracle.json"),
    ]


def test_oracle_cannot_be_profiled_or_phase_broadened(tmp_path):
    module = importlib.import_module("foundation_attribution")
    entry = {"project": "/runtime", "receipt": "/receipt.json"}
    command = module.invocation(entry, "oracle", tmp_path / "oracle.json")
    assert "cProfile" not in command
    for phase, profile in [("oracle", tmp_path / "p"), ("pipeline", None), ("validate", None)]:
        with pytest.raises(ValueError, match="closed diagnostic"):
            module.invocation(entry, phase, tmp_path / "oracle.json", profile)


def test_integrity_failure_never_becomes_completed_diagnostic(tmp_path):
    module = importlib.import_module("foundation_attribution")
    for changed in ("payload", "lock", "harness", "installed"):
        with pytest.raises(ValueError, match="changed"):
            module.require_unchanged(
                {key: "original" for key in ("payload", "lock", "harness", "installed")},
                {
                    key: "changed" if key == changed else "original"
                    for key in ("payload", "lock", "harness", "installed")
                },
            )


@pytest.mark.parametrize("failure", [None, "worker", "lock"])
def test_diagnostic_retains_failure_and_never_claims_acceptance(tmp_path, monkeypatch, failure):
    module = importlib.import_module("foundation_attribution")
    monkeypatch.setattr(module, "require_parent_interpreter", lambda: None)
    monkeypatch.setattr(module.platform, "system", lambda: "Linux")
    monkeypatch.setattr(module.platform, "machine", lambda: "x86_64")
    monkeypatch.setattr(module, "host_configuration", lambda *args: {})
    monkeypatch.setattr(module, "snapshot", lambda: {"host": "fixture"})
    monkeypatch.setattr(module, "prepare", lambda *args, **kwargs: {})
    monkeypatch.setattr(module, "attest", lambda *args: {"native": "original"})
    monkeypatch.setattr(module, "export_profile", lambda path: [{"calls": 1}])
    project = tmp_path / "runtime"
    project.mkdir()
    lock = project / "uv.lock"
    lock.write_text("original")
    entry = {"project": str(project), "receipt": "/original/receipt.json"}
    monkeypatch.setattr(
        module, "runtimes", lambda *args, **kwargs: {"shacl": {"base": entry, "head": entry}}
    )
    calls = []

    def run(args, **kwargs):
        calls.append(args)
        assert kwargs["check"] is True
        if failure == "worker":
            raise module.subprocess.CalledProcessError(1, args)
        if "cProfile" in args:
            Path(args[args.index("-o") + 1]).write_bytes(b"original profile")
        if failure == "lock":
            lock.write_text("changed")

    monkeypatch.setattr(module.subprocess, "run", run)
    output = tmp_path / "diagnostic"
    if failure:
        with pytest.raises((ValueError, module.subprocess.CalledProcessError)):
            module.diagnose(output)
    else:
        module.diagnose(output)
    state = json.loads((output / "diagnostic.json").read_text())
    assert state["performance_eligible"] is False
    assert state["status"] == ("INCOMPLETE_DIAGNOSTIC" if failure else "COMPLETE_DIAGNOSTIC_ONLY")
    assert len(calls) == (1 if failure == "worker" else 7)


def test_workflow_is_manual_read_only_and_retains_failed_profiles():
    root = Path(__file__).resolve().parents[1]
    text = (root / ".github/workflows/foundation-phase-attribution.yml").read_text()
    assert "workflow_dispatch:" in text
    assert "push:" not in text and "pull_request:" not in text
    assert "actions: read" in text and "contents: read" in text
    assert "if: always()" in text
    assert "foundation_attribution.py" in text
    assert "foundation_current.py" not in text
    assert "include-hidden-files: true" in text
