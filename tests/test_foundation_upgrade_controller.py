"""A successful comparison requires every workload and final integrity guard."""

import importlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


@pytest.fixture(params=["foundation_upgrade", "foundation_cohort"])
def controller(request):
    return importlib.import_module(request.param)


def test_parent_bytecode_guard_runs_before_preparation(tmp_path, monkeypatch, controller):
    monkeypatch.setattr(sys, "dont_write_bytecode", False)
    monkeypatch.setattr(
        controller, "prepare", lambda *args: pytest.fail("Preparation must not run")
    )
    output = tmp_path / "comparison"
    with pytest.raises(ValueError, match="bytecode"):
        controller.compare(output)
    assert not output.exists()


@pytest.mark.parametrize(
    "defect", [None, "producer", "payload", "lock", "harness", "attestation", "budget", "host-end"]
)
def test_pass_requires_all_stages_and_unchanged_inputs(tmp_path, monkeypatch, defect, controller):
    calls = []
    output = tmp_path / "comparison"
    scripts = tmp_path / "scripts"
    scripts.mkdir()
    (scripts / "controller.py").write_text("original harness")
    monkeypatch.setattr(controller, "ROOT", scripts)
    monkeypatch.setattr(controller, "require_parent_interpreter", lambda: None)
    monkeypatch.setattr(controller, "host_configuration", lambda *args: {"target": "fixture"})
    snapshots = 0

    def snapshot():
        nonlocal snapshots
        snapshots += 1
        if defect == "host-end" and snapshots == 3:
            raise ValueError("Host snapshot failed")
        return {"host": "fixture", "load_average": [0.0, 0.0, 0.0]}

    monkeypatch.setattr(controller, "snapshot", snapshot)

    def prepare(folder, host):
        calls.append("prepare")
        if defect == "producer":
            raise ValueError("Producer unavailable")
        (folder / "originals").mkdir()
        (folder / "originals/provider.whl").write_bytes(b"original")
        (folder / "work").mkdir()
        return {"peers": {"SHACL_SOURCE": str(tmp_path / "peer")}}

    def runtimes(inputs, folder):
        calls.append("runtimes")
        (folder / "runtime-inputs").mkdir()
        (folder / "runtime-inputs/receipt.json").write_text("original receipt")
        projects = {}
        for suite in ("shacl", "nt"):
            projects[suite] = {}
            for arm in ("base", "head"):
                project = folder / "work" / f"{suite}-{arm}"
                project.mkdir()
                (project / "uv.lock").write_text("original lock")
                projects[suite][arm] = {"project": str(project)}
        return projects

    def attest(projects, folder, phase):
        calls.append("attest-" + phase)
        return {
            "shacl": {
                "native": "changed" if defect == "attestation" and phase == "end" else "original"
            }
        }

    class Measurement:
        def __init__(self, folder):
            self.output = folder
            folder.mkdir()
            self.state = {"status": "RUNNING_NOT_PASSED"}

        def shacl(self, projects):
            calls.append("shacl")

        def save(self):
            (self.output / "results.json").write_text(json.dumps(self.state))

        def finish(self):
            calls.append("finish")
            if defect == "budget":
                raise ValueError("Performance budget exceeded")
            self.state["status"] = "PASS"
            self.save()

    def matched(*args):
        calls.append("matched")

    def nt(measurement, projects):
        calls.append("nt")
        if defect == "payload":
            (output / "originals/provider.whl").write_bytes(b"changed")
        elif defect == "lock":
            (Path(projects["nt"]["head"]["project"]) / "uv.lock").write_text("changed")
        elif defect == "harness":
            (scripts / "controller.py").write_text("changed")

    def published(*args):
        calls.append("published")
        return {"status": "NOT_PASSED" if defect == "published" else "PASS"}

    if controller.__name__ == "foundation_upgrade":
        monkeypatch.setattr(controller, "published", published, raising=False)

    for name, value in {
        "prepare": prepare,
        "runtimes": runtimes,
        "attest": attest,
        "Measurement": Measurement,
        "matched": matched,
        "nt": nt,
    }.items():
        monkeypatch.setattr(controller, name, value)
    if defect is None:
        controller.compare(output)
        assert calls == [
            "prepare",
            "runtimes",
            "attest-start",
            "shacl",
            "matched",
            "nt",
            *(["published"] if controller.__name__ == "foundation_upgrade" else []),
            "attest-end",
            "finish",
        ]
    else:
        with pytest.raises(ValueError):
            controller.compare(output)
    request = json.loads((output / "request.json").read_text())
    assert request["status"] == ("PASS" if defect is None else "NOT_PASSED")
    assert (output / "authority/host-end.json").is_file() == (defect != "host-end")
    if defect == "producer":
        assert calls == ["prepare"]
        assert not (output / "measurements").exists()
    elif defect is not None:
        result = json.loads((output / "measurements/results.json").read_text())
        assert result["status"] == "NOT_PASSED"
        if defect not in {"budget", "host-end", "published"}:
            assert "finish" not in calls


def test_relative_pass_cannot_ignore_failed_published_acceptance(tmp_path, monkeypatch):
    controller = importlib.import_module("foundation_upgrade")
    test_pass_requires_all_stages_and_unchanged_inputs(
        tmp_path, monkeypatch, "published", controller
    )
