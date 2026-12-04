"""Charts must retain measured values, cohort identities and adverse results."""

import importlib.util
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))


def data_module():
    path = ROOT / "scripts/performance_chart_data.py"
    spec = importlib.util.spec_from_file_location("performance_chart_data", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_serialization_charts_include_the_slower_published_release():
    plots = {plot.slug: plot for plot in data_module().load(ROOT)}
    time = plots["serialization-time"]
    original, published, candidate = time.series
    assert "0.2.0a14" in published[0]
    assert "unreleased" in candidate[0]
    assert all(old > baseline for old, baseline in zip(published[1], original[1], strict=True))
    assert all(new < baseline for new, baseline in zip(candidate[1], original[1], strict=True))
    source = json.loads((ROOT / "docs/benchmarks/nt-2026-10-23.json").read_text())
    for label, values in time.series:
        arm = next(key for key, record in source["arms"].items() if record["package"] == label)
        expected = [
            next(
                row["median_wall_ms"]
                for row in source["rows"]
                if (row["total_triples"], row["output"], row["arm"]) == (100000, output, arm)
            )
            for output in ("str", "utf8")
        ]
        assert list(values) == expected


@pytest.mark.parametrize("value", [0, -1, float("nan"), float("inf"), True])
def test_invalid_or_missing_measurements_fail(value):
    with pytest.raises(ValueError):
        data_module().positive(value)


def test_missing_readme_table_cannot_silently_create_a_chart():
    with pytest.raises(ValueError, match="missing"):
        data_module().table("# no measurements", "Graph isomorphism")


def test_chart_captions_explain_the_work_without_repeating_measurement_dates():
    plots = data_module().load(ROOT)
    for plot in plots:
        assert plot.measured_on
        assert plot.measured_on not in plot.subtitle
        assert "cohort" not in plot.subtitle
        assert "Shared dataset pipeline" not in plot.title
    readme = (ROOT / "README.md").read_text()
    assert "### Load, infer and validate" in readme
    assert "loads RDF" in readme
    assert "same in-memory dataset" in " ".join(readme.split())
    assert all("including an unpublished facade" not in plot.subtitle for plot in plots)


def test_light_and_dark_svg_exports_retain_text_and_source_receipts(tmp_path):
    data_module()
    from performance_charts import render

    plots = data_module().load(ROOT)
    render(plots, tmp_path, ROOT)
    for plot in plots:
        for theme in ("light", "dark"):
            svg = (tmp_path / f"{plot.slug}-{theme}.svg").read_text()
            assert "<svg" in svg
            assert plot.unit in svg
            assert "Lower is better" in svg
            assert "<text" in svg
            assert not any(
                value.startswith(("http:", "https:"))
                for element in ET.fromstring(svg).iter()
                for value in element.attrib.values()
            ), "SVGs must not carry external references, including inert RDF metadata"
    receipt = json.loads((tmp_path / "chart-data.json").read_text())
    assert len(receipt["plots"]) == len(plots)
    assert set(receipt["sources"]) == {
        "README.md",
        "docs/benchmarks/nt-2026-10-23.json",
        "docs/benchmarks/published-trio-2026-12-04.json",
    }


def test_long_candidate_legend_does_not_overlap_the_axis_label(tmp_path, monkeypatch):
    data_module()
    import matplotlib.pyplot as plt
    from performance_charts import render

    original_close = plt.close

    def checked_close(figure=None):
        if hasattr(figure, "canvas"):
            figure.canvas.draw()
            renderer = figure.canvas.get_renderer()
            for legend in figure.legends:
                for axis in figure.axes:
                    assert not legend.get_window_extent(renderer).overlaps(
                        axis.xaxis.label.get_window_extent(renderer)
                    ), "Candidate legend obscures the measurement unit/axis label"
        original_close(figure)

    monkeypatch.setattr(plt, "close", checked_close)
    plots = [plot for plot in data_module().load(ROOT) if plot.slug == "serialization-time"]
    render(plots, tmp_path, ROOT)
