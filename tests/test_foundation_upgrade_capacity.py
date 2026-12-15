"""An oversubscribed host must fail before original input preparation."""

import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_upgrade as controller
from foundation_comparison_finalize import finalize


@pytest.mark.parametrize(
    "system,machine", [("Darwin", "arm64"), ("Linux", "aarch64"), ("Windows", "AMD64")]
)
def test_saturated_host_is_rejected_before_preparation(tmp_path, monkeypatch, system, machine):
    monkeypatch.setattr(controller.platform, "system", lambda: system)
    monkeypatch.setattr(controller.platform, "machine", lambda: machine)
    monkeypatch.setattr(controller, "host_configuration", lambda *args: {"test_host": True})
    monkeypatch.setattr(controller, "require_parent_interpreter", lambda: None)
    monkeypatch.setattr(controller.os, "cpu_count", lambda: 16)
    monkeypatch.setattr(controller, "snapshot", lambda: {"load_average": [41.48, 50.11, 39.72]})
    monkeypatch.setattr(
        controller, "prepare", lambda *args: pytest.fail("Preparation must not run")
    )
    output = tmp_path / "comparison"
    with pytest.raises(ValueError, match="CPU capacity"):
        controller.compare(output)
    request = json.loads((output / "request.json").read_text())
    assert request["status"] == "NOT_PASSED"
    assert not (output / "measurements").exists()


@pytest.mark.parametrize(
    "load,cpus",
    [([17.0, 0.0, 0.0], 16), ([0.0, 17.0, 0.0], 16), ([0.0, 0.0, 17.0], 16)],
)
def test_each_retained_load_window_must_fit_capacity(load, cpus):
    with pytest.raises(ValueError, match="CPU capacity"):
        controller.require_host_capacity({"load_average": load}, cpus)


def test_available_capacity_is_admitted():
    controller.require_host_capacity({"load_average": [1.0, 2.0, 3.0]}, 16)


@pytest.mark.parametrize(
    "record,cpus",
    [
        ({}, 16),
        ({"load_average": [0.0]}, 16),
        ({"load_average": [float("nan"), 0, 0]}, 16),
        ({"load_average": [0, 0, 0]}, None),
        ({"load_average": [0, 0, 0]}, 0),
    ],
)
def test_missing_or_invalid_host_evidence_is_rejected(record, cpus):
    with pytest.raises(ValueError, match="capacity evidence"):
        controller.require_host_capacity(record, cpus)


def test_final_capacity_failure_retains_evidence_and_invalidates_pass(tmp_path):
    state = {"status": "PASS"}
    measurement = SimpleNamespace(state={"status": "PASS"}, save=lambda: None)
    snapshot = {"load_average": [17.0, 0.0, 0.0]}
    with pytest.raises(ValueError, match="CPU capacity"):
        finalize(
            tmp_path,
            state,
            measurement,
            lambda: snapshot,
            validate_snapshot=lambda record: controller.require_host_capacity(record, 16),
        )
    assert json.loads((tmp_path / "authority/host-end.json").read_text()) == snapshot
    assert json.loads((tmp_path / "request.json").read_text())["status"] == "NOT_PASSED"
    assert measurement.state["status"] == "NOT_PASSED"
