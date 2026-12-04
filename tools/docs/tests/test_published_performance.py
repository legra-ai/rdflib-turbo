"""Published charts retain every size and derive all metrics from raw samples."""

import hashlib
import json
import statistics
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))


def test_published_pipeline_charts_match_all_verified_samples():
    from performance_chart_data import load

    evidence = json.loads((ROOT / "docs/benchmarks/published-trio-2026-12-04.json").read_text())
    assert evidence["status"] == "VERIFIED_ORIGINAL_PUBLISHED_BENCHMARK"
    with (ROOT / evidence["artifact_path"]).open("rb") as stream:
        assert hashlib.file_digest(stream, "sha256").hexdigest() == evidence["archive_sha256"]
    assert len(evidence["rows"]) == 14
    rows = [row for row in evidence["rows"] if row["contract"] == "pipeline"]
    assert {(r["case"], r["nodes"]) for r in rows} == {
        (mode, size) for mode in ("pipeline_rdfs", "pipeline_owlrl") for size in (100, 1000, 10000)
    }
    for row in evidence["rows"]:
        for result in row["values"].values():
            assert len(result["samples_ns"]) == len(result["samples_cpu_ns"]) == 7
            assert len(result["memory_peak_rss_bytes"]) == 3
            assert result["median_ns"] == statistics.median(result["samples_ns"])
            assert result["median_cpu_ns"] == statistics.median(result["samples_cpu_ns"])
            assert result["median_peak_rss_bytes"] == statistics.median(
                result["memory_peak_rss_bytes"]
            )
        if row["comparison"]["status"] != "equal":
            assert row["comparison"]["speedup"] is None
    plots = {plot.slug: plot for plot in load(ROOT)}
    for slug, field, divisor in (
        ("pipeline-time", "median_ns", 1e6),
        ("pipeline-cpu", "median_cpu_ns", 1e6),
        ("pipeline-memory", "median_peak_rss_bytes", 2**20),
    ):
        plot = plots[slug]
        assert len(plot.labels) == 6
        assert [name for name, _ in plot.series] == ["Original Python packages", "Turbo packages"]
        for arm, (_, values) in zip(
            ("python-reference", "published-trio"), plot.series, strict=True
        ):
            assert values == pytest.approx([r["values"][arm][field] / divisor for r in rows])
    for row in rows:
        reference, turbo = (row["values"][n] for n in ("python-reference", "published-trio"))
        assert reference["stable"] and turbo["stable"]
        assert reference["observation_sha256"] == turbo["observation_sha256"]
        assert row["comparison"]["status"] == "equal"
        assert row["comparison"]["speedup"] == pytest.approx(
            reference["median_ns"] / turbo["median_ns"]
        )


def test_performance_section_retains_small_input_memory_cost_and_cpu():
    readme = (ROOT / "README.md").read_text()
    performance = readme.split("### Load, infer and validate", 1)[1].split("\n### ", 1)[0]
    assert "CPU" in performance
    assert "more" in performance.lower() and "small" in performance.lower()
    assert "unpublished" not in performance
