"""Preserve original shared-pipeline and drop-in timing boundaries."""

import copy
import hashlib
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_published_worker as worker


def complete_observation():
    return {
        "closure": {"ordinary": "complete", "full": "complete", "generalized_triples": 0},
        "report": {"conforms": True, "graph": "complete", "text": "complete"},
    }


def test_worker_cli_starts_under_the_actual_isolated_interpreter_contract():
    script = Path(__file__).resolve().parents[1] / "scripts/foundation_published_worker.py"
    result = subprocess.run(
        [sys.executable, "-I", "-B", str(script), "--help"],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    assert "--receipt" in result.stdout and "--oracle" in result.stdout


@pytest.mark.parametrize("backend", ["reference", "turbo_shared"])
@pytest.mark.parametrize("kind", ["time", "memory"])
def test_pipeline_calls_the_original_employee_fixture_worker(backend, kind):
    observation = complete_observation()
    raw = {
        "stable": True,
        "observation": observation,
        "observations": [observation] * (2 if kind == "time" else 1),
        "samples_ns": [20] if kind == "time" else [],
        "samples_cpu_ns": [10] if kind == "time" else [],
        "peak_rss_bytes": 30,
    }
    original = SimpleNamespace(worker=Mock(return_value=raw))
    result = worker.pipeline(original, "pipeline_rdfs", backend, kind)
    original.worker.assert_called_once_with(
        {"operation": "pipeline_rdfs", "nodes": 10000, "backend": backend}, 1, kind
    )
    assert result["worker_records"] == raw
    assert result["peak_bytes"] == 30
    assert result["warmup_complete"] == (kind == "time")


@pytest.mark.parametrize("defect", ["unstable", "partial", "warmup", "extra", "nonpositive"])
def test_incomplete_pipeline_measurements_fail(defect):
    observation = complete_observation()
    raw = {
        "stable": True,
        "observation": observation,
        "observations": [observation, observation],
        "samples_ns": [20],
        "samples_cpu_ns": [10],
        "peak_rss_bytes": 30,
    }
    if defect == "unstable":
        raw["stable"] = False
    elif defect == "partial":
        raw["observations"][1] = {"closure": "ordinary only"}
    elif defect == "warmup":
        raw["observations"].pop()
    elif defect == "extra":
        raw["samples_ns"].append(20)
    else:
        raw["samples_ns"][0] = 0
    with pytest.raises(ValueError):
        worker.pipeline(
            SimpleNamespace(worker=lambda *args: raw), "pipeline_rdfs", "turbo_shared", "time"
        )


@pytest.mark.parametrize("backend", ["reference", "turbo"])
@pytest.mark.parametrize("kind", ["time", "memory"])
def test_drop_in_passes_original_rdflib_graph_inside_the_timed_call(backend, kind):
    graph, shapes = ["original RDFLib terms"], object()
    case = {"data": graph, "shapes": shapes, "name": "original", "options": {"advanced": True}}
    expected = (False, object(), "original report")
    calls = []

    def validate(data, **options):
        assert data is graph and options == {"shacl_graph": shapes, "advanced": True}
        calls.append("validate")
        return expected

    matrix = SimpleNamespace(
        make_case=Mock(return_value=case),
        pyshacl=SimpleNamespace(validate=validate),
        turbo=SimpleNamespace(validate=validate),
        require_same_report=Mock(),
    )

    def timed(operation, oracle):
        calls.append("timer-start")
        oracle(operation())
        return {"cpu_ns": 10, "wall_ns": 20, "peak_bytes": 30}

    before = copy.copy(graph)
    input_check = Mock()
    result = worker.drop_in(matrix, "rules", backend, kind, expected, timed, input_check)
    matrix.make_case.assert_called_once_with("rules", 1000, 1)
    input_check.assert_called_once_with(case)
    assert graph == before
    assert calls == (["validate"] if kind == "time" else []) + ["timer-start", "validate"]
    assert result["warmup_complete"] == (kind == "time")
    assert result["oracle"] is True


def test_copying_legacy_backend_is_not_a_shared_dataset_substitute():
    with pytest.raises(ValueError, match="shared"):
        worker.pipeline(SimpleNamespace(), "pipeline_rdfs", "turbo", "time")


def test_ordinary_only_projection_cannot_certify_the_published_pipeline():
    observation = complete_observation()
    del observation["closure"]["full"]
    raw = {
        "stable": True,
        "observation": observation,
        "observations": [observation, observation],
        "samples_ns": [20],
        "samples_cpu_ns": [10],
        "peak_rss_bytes": 30,
    }
    with pytest.raises(ValueError, match="complete"):
        worker.pipeline(
            SimpleNamespace(worker=lambda *args: raw), "pipeline_rdfs", "turbo_shared", "time"
        )


@pytest.mark.parametrize("changed", [False, True])
def test_original_worker_sources_are_checked_before_use(tmp_path, changed):
    hashes = {}
    for name in worker.SOURCES:
        path = tmp_path / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(name)
        hashes[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    receipt = {
        "fixture": str(tmp_path / "benchmarks/matrix.py"),
        "fixture_sha256": hashes["benchmarks/matrix.py"],
        "published_sources": hashes,
    }
    if changed:
        (tmp_path / "benchmarks/companions.py").write_text("changed original")
        with pytest.raises(ValueError, match="source changed"):
            worker.verify_sources(receipt)
    else:
        assert worker.verify_sources(receipt) == tmp_path
