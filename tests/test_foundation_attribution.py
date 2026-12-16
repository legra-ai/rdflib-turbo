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
    selection = {name: name == "foundation-phase-attribution" for name in module.MODES}
    if failure:
        with pytest.raises((ValueError, module.subprocess.CalledProcessError)):
            module.diagnose(output, selection=selection)
    else:
        module.diagnose(output, selection=selection)
    state = json.loads((output / "diagnostic.json").read_text())
    assert state["performance_eligible"] is False
    assert state["status"] == ("INCOMPLETE_DIAGNOSTIC" if failure else "COMPLETE_DIAGNOSTIC_ONLY")
    assert len(calls) == (1 if failure == "worker" else 7)


def test_dispatch_is_read_only_and_excludes_release_and_measurements():
    from tests.test_foundation_upgrade_workflow import workflow

    document = workflow()
    mode = "foundation-phase-attribution"
    assert document["on"]["workflow_dispatch"]["inputs"][mode]["default"] == "false"
    job = document["jobs"][mode]
    assert job["permissions"] == {"contents": "read", "actions": "read"}
    assert job["if"] == (
        f"github.event_name == 'workflow_dispatch' && inputs['{mode}']"
        " && !inputs['foundation-floor-attribution']"
    )
    assert "foundation_attribution.py" in str(job)
    assert "foundation_current.py" not in str(job)
    for name in (
        "plan",
        "approve-release",
        "prepare",
        "test",
        "inference-comparison",
        "foundation-cohort-comparison",
        "foundation-upgrade-comparison",
        "foundation-current-comparison",
    ):
        assert f"!inputs['{mode}']" in document["jobs"][name]["if"]
    (upload,) = [step for step in job["steps"] if "upload-artifact" in step.get("uses", "")]
    assert upload["if"] == "always()"
    assert upload["with"]["include-hidden-files"] == "true"


@pytest.mark.parametrize(
    "other",
    [
        None,
        "foundation-current-comparison",
        "foundation-upgrade-comparison",
        "foundation-cohort-comparison",
        "inference-comparison",
    ],
)
def test_dispatch_selection_rejects_every_simultaneous_comparison(other):
    module = importlib.import_module("foundation_attribution")
    selected = {
        name: False
        for name in (
            "foundation-phase-attribution",
            "foundation-current-comparison",
            "foundation-upgrade-comparison",
            "foundation-cohort-comparison",
            "inference-comparison",
        )
    }
    selected["foundation-phase-attribution"] = True
    if other:
        selected[other] = True
        with pytest.raises(ValueError, match="only phase attribution"):
            module.require_selection(selected)
    else:
        module.require_selection(selected)
