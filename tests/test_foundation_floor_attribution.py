"""Instrumented floor diagnostics retain exact inputs and cannot claim acceptance."""

import importlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


@pytest.mark.parametrize(
    "case", ["shared-rdfs-10000", "matched-literal-reflexivity-1000", "matched-literal-type-1000"]
)
def test_profiles_preserve_isolated_original_worker_commands(tmp_path, case):
    module = importlib.import_module("foundation_floor_attribution")
    entry = {"project": "/runtime", "receipt": "/receipt.json"}
    args = module.invocation(
        entry,
        tmp_path,
        case,
        "head",
        profile=tmp_path / "pstats",
        oracle=None if case == "shared-rdfs-10000" else tmp_path / "oracle",
        proof=None if case == "shared-rdfs-10000" else tmp_path / "proof",
    )
    assert args[:10] == [
        "uv",
        "run",
        "--project",
        "/runtime",
        "--python",
        "3.13.18",
        "--locked",
        "python",
        "-I",
        "-B",
    ]
    assert args[10:14] == ["-m", "cProfile", "-o", str(tmp_path / "pstats")]
    assert Path(args[14]).name == (
        "foundation_published_worker.py"
        if case == "shared-rdfs-10000"
        else "matched_graph_driver.py"
    )
    if case == "shared-rdfs-10000":
        assert args[15:] == [
            "--receipt",
            "/receipt.json",
            "--case",
            case,
            "--arm",
            "head",
            "--kind",
            "time",
        ]
    else:
        job = json.loads(args[args.index("--worker") + 1])
        assert job == {
            "kind": "sample",
            "backend": "turbo",
            "width": 1000,
            "profile": module.PUBLISHED_CASES[case]["operation"],
            "oracle": str(tmp_path / "oracle"),
        }


@pytest.mark.parametrize(
    "case,arm,profile",
    [
        ("new-case", "head", "p"),
        ("shared-rdfs-10000", "head", None),
        ("shared-rdfs-10000", "reference", "p"),
        ("shared-rdfs-10000", "other", "p"),
    ],
)
def test_undeclared_or_ambiguous_profile_requests_fail(tmp_path, case, arm, profile):
    module = importlib.import_module("foundation_floor_attribution")
    with pytest.raises(ValueError, match="closed floor"):
        module.invocation(
            {"project": "/runtime", "receipt": "/receipt"}, tmp_path, case, arm, profile=profile
        )


def test_every_other_manual_mode_is_refused():
    module = importlib.import_module("foundation_floor_attribution")
    selected = {name: name == module.MODE for name in module.MODES}
    module.require_selection(selected)
    for name in module.MODES:
        if name != module.MODE:
            with pytest.raises(ValueError, match="only floor"):
                module.require_selection({**selected, name: True})


@pytest.mark.parametrize("failure", [None, "worker", "lock", "packet", "source"])
def test_diagnostic_checks_final_case_and_retains_failed_integrity(tmp_path, monkeypatch, failure):
    module = importlib.import_module("foundation_floor_attribution")
    monkeypatch.setattr(module, "require_parent_interpreter", lambda: None)
    monkeypatch.setattr(module.platform, "system", lambda: "Linux")
    monkeypatch.setattr(module.platform, "machine", lambda: "x86_64")
    monkeypatch.setattr(module, "host_configuration", lambda *args: {})
    monkeypatch.setattr(module, "snapshot", lambda: {})
    peer = tmp_path / "peer"
    receipt = tmp_path / "receipt.json"
    receipt.write_text("{}")
    project = tmp_path / "runtime"
    project.mkdir()
    lock = project / "uv.lock"
    lock.write_text("original")
    entry = {"project": str(project), "receipt": str(receipt)}

    def prepare(*args, **kwargs):
        assert kwargs == {"case": module.CASE, "peer_preparer": module.final_peers}
        return {"peers": {"SHACL_SOURCE": str(peer)}}

    monkeypatch.setattr(module, "prepare", prepare)
    monkeypatch.setattr(
        module, "runtimes", lambda *args, **kwargs: {"shacl": {"base": entry, "head": entry}}
    )
    monkeypatch.setattr(module, "inventory", lambda *args: {})
    monkeypatch.setattr(module, "attest", lambda *args: {"shacl": {"base": {}, "head": {}}})
    drifted = False

    def verify_sources(*args):
        if drifted:
            raise ValueError("original source changed")
        return peer

    monkeypatch.setattr(module, "verify_sources", verify_sources)
    monkeypatch.setattr(module, "export_profile", lambda *args: [])
    monkeypatch.setattr(module, "matched_packet", lambda *args: {})

    def packet(*args):
        if failure == "packet":
            raise ValueError("invalid original packet")
        return {}, {"original": True}

    monkeypatch.setattr(module, "original_packet", packet)
    monkeypatch.setattr(
        module,
        "read_proof",
        lambda *args: {
            "authority": {"native_sha256": {}},
            "observation": {"before": {"normalize_literals": True}, "error": None},
        },
    )

    def invoke(args, log):
        nonlocal drifted
        if failure == "worker":
            raise ValueError("worker failed")
        if failure == "lock":
            lock.write_text("changed")
        log.write_text("{}")
        if "--proof" in args:
            Path(args[args.index("--proof") + 1]).write_bytes(b"original proof")
        if "cProfile" in args:
            Path(args[args.index("-o") + 1]).write_bytes(b"original profile")
            if failure == "source" and "matched-literal-type-1000-head" in str(args):
                drifted = True
        if "--proof" in args:
            return {"sha256": module.sha(Path(args[args.index("--proof") + 1]))}
        return {}

    monkeypatch.setattr(module, "invoke", invoke)
    output = tmp_path / "diagnostic"
    selected = {name: name == module.MODE for name in module.MODES}
    if failure:
        with pytest.raises(ValueError):
            module.diagnose(output, selection=selected)
    else:
        module.diagnose(output, selection=selected)
    state = json.loads((output / "diagnostic.json").read_text())
    assert state["performance_eligible"] is False
    assert "acceptance" not in state
    assert state["head"] == "36b94d84861f78ce6822297c0774a2fbe6051207"
    assert state["status"] == ("INCOMPLETE_DIAGNOSTIC" if failure else "COMPLETE_DIAGNOSTIC_ONLY")
    if not failure:
        assert len(state["profiles"]) == 6


def test_floor_dispatch_is_read_only_and_excludes_every_other_mode():
    from tests.test_foundation_upgrade_workflow import workflow

    document = workflow()
    mode = "foundation-floor-attribution"
    assert document["on"]["workflow_dispatch"]["inputs"][mode]["default"] == "false"
    job = document["jobs"][mode]
    assert job["permissions"] == {"contents": "read", "actions": "read"}
    assert "foundation_floor_attribution.py" in str(job)
    for name in (
        "plan",
        "approve-release",
        "prepare",
        "test",
        "inference-comparison",
        "foundation-cohort-comparison",
        "foundation-upgrade-comparison",
        "foundation-current-comparison",
        "foundation-phase-attribution",
    ):
        assert f"!inputs['{mode}']" in document["jobs"][name]["if"]
    (upload,) = [step for step in job["steps"] if "upload-artifact" in step.get("uses", "")]
    assert upload["if"] == "always()"
    assert upload["with"]["include-hidden-files"] == "true"
