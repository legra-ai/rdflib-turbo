"""The reviewable Fletcher preview retains measurements and local assets."""

import hashlib
import importlib.util
import json
import sys
import xml.etree.ElementTree as ET
from dataclasses import asdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))


def test_fletcher_svg_has_no_active_glyph_references():
    for path in (ROOT / "docs/assets/fletcher").glob("*.svg"):
        tags = {element.tag.rsplit("}", 1)[-1] for element in ET.parse(path).iter()}
        assert not tags & {"use", "symbol"}, path.name


def test_fletcher_preview_retains_all_measured_values_and_font():
    from fletcher_performance import render
    from performance_chart_data import load

    for plot in load(ROOT):
        for theme in ("light", "dark"):
            source = render(plot, theme)
            assert "@preview/fletcher:0.6.0" in source
            assert 'font: "SF NS", fallback: false' in source
            assert "Independent linear axes from zero" in source
            assert source.count("    node(") == len(plot.labels) * len(plot.series)
            for _, values in plot.series:
                for value in values:
                    assert json.dumps(f"{value:,.2f}") in source
            path = ROOT / "docs/assets/fletcher" / f"{plot.slug}-{theme}.typ"
            assert path.read_text() == source
            for index in range(len(plot.labels)):
                maximum = max(values[index] for _, values in plot.series)
                for _, values in plot.series:
                    assert f"width: {values[index] / maximum * 300:.8f}pt" in source


def test_fletcher_preview_receipt_matches_values_and_original_images():
    from performance_chart_data import load

    assets = ROOT / "docs/assets/fletcher"
    receipt = json.loads((assets / "receipt.json").read_text())
    assert receipt["plots"] == json.loads(json.dumps([asdict(plot) for plot in load(ROOT)]))
    assert receipt["font"] == "SF NS"
    assert len(receipt["files"]) == 24
    for name, digest in receipt["files"].items():
        assert Path(name).name == name
        assert hashlib.sha256((assets / name).read_bytes()).hexdigest() == digest
    assert not list(assets.glob("*.ttf"))


def test_fletcher_preview_is_local_in_grapharch_source(tmp_path):
    spec = importlib.util.spec_from_file_location("docs_source", ROOT / "scripts/docs_source.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    output = tmp_path / "source"
    module.build(output)
    preview = (output / "reference-fletcher-preview.md").read_text()
    assert "assets/fletcher/pipeline-time-light.svg" in preview
    for source in (ROOT / "docs/assets/fletcher").glob("*.svg"):
        assert (output / "assets/fletcher" / source.name).read_bytes() == source.read_bytes()
    assert not list(output.rglob("*.ttf"))
