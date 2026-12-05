"""Try Fletcher charts against the unchanged authoritative chart data."""

import argparse
import copy
import hashlib
import json
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from dataclasses import asdict
from pathlib import Path

from performance_chart_data import load

ROOT = Path(__file__).resolve().parents[1]


def inline_glyphs(path):
    """Emit inert paths accepted by GraphArch's SVG image policy."""
    svg = "{http://www.w3.org/2000/svg}"
    href = "{http://www.w3.org/1999/xlink}href"
    tree = ET.parse(path)
    root = tree.getroot()
    symbols = {element.attrib["id"]: element for element in root.iter(svg + "symbol")}
    for parent in list(root.iter()):
        for index, element in enumerate(list(parent)):
            if element.tag != svg + "use":
                continue
            reference = element.attrib[href]
            if not reference.startswith("#") or reference[1:] not in symbols:
                raise ValueError(f"Unknown or external glyph reference: {reference}")
            attributes = {k: v for k, v in element.attrib.items() if k not in (href, "x", "y")}
            x, y = element.attrib.get("x", "0"), element.attrib.get("y", "0")
            group = ET.Element(svg + "g", attributes)
            glyph = ET.SubElement(group, svg + "g", {"transform": f"translate({x} {y})"})
            for child in symbols[reference[1:]]:
                glyph.append(copy.deepcopy(child))
            parent.remove(element)
            parent.insert(index, group)
    for definitions in list(root.findall(svg + "defs")):
        if any(child.tag != svg + "symbol" for child in definitions):
            raise ValueError("Unexpected non-glyph SVG definitions")
        root.remove(definitions)
    ET.register_namespace("", svg[1:-1])
    tree.write(path, encoding="unicode")


def quoted(value):
    return json.dumps(value, ensure_ascii=False)


def render(plot, theme):
    dark = theme == "dark"
    fg = "#e2e8f0" if dark else "#172b40"
    muted = "#a9b8cb" if dark else "#52667a"
    bg = "#101827" if dark else "#ffffff"
    colors = ["#94a3b8", "#fbbf24", "#2dd4bf"] if dark else ["#64748b", "#d97706", "#0f766e"]
    if len(plot.series) == 2:
        colors = [colors[0], colors[2]]
    lines = [
        '#import "@preview/fletcher:0.6.0": diagram, node',
        f'#set page(width: 680pt, height: auto, margin: 22pt, fill: rgb("{bg}"))',
        f'#set text(font: "SF NS", fallback: false, size: 10pt, fill: rgb("{fg}"))',
        "#set par(leading: 5pt)",
        f'#text(size: 19pt, weight: "bold", {quoted(plot.title)})',
        "#v(7pt)",
        f'#text(fill: rgb("{muted}"), {quoted(plot.subtitle)})',
        "#v(9pt)",
        f'#text(size: 9pt, fill: rgb("{muted}"), {quoted(plot.unit + " · Lower is better · Independent linear axes from zero")})',
        "#v(8pt)",
    ]
    for i, label in enumerate(plot.labels):
        maximum = max(values[i] for _, values in plot.series)
        lines += [f'#text(weight: "bold", {quoted(label)})', "#v(5pt)"]
        for arm, (name, values) in enumerate(plot.series):
            width = values[i] / maximum * 300
            lines += [
                "#grid(columns: (160pt, 310pt, 1fr), align: (left, left, right), column-gutter: 10pt,",
                f'  text(size: 9pt, fill: rgb("{muted}"), {quoted(name)}),',
                "  box(width: 310pt, height: 14pt)[#diagram(",
                "    spacing: 1pt, axes: (ltr, btt), node-stroke: none,",
                f'    node((0, 0), [], width: {width:.8f}pt, height: 12pt, inset: 0pt, fill: rgb("{colors[arm]}")),',
                "  )],",
                f'  text(weight: "bold", {quoted(f"{values[i]:,.2f}")}),',
                ")",
                "#v(1pt)",
            ]
        lines += ["#v(5pt)"]
    lines += [
        f'#text(size: 8pt, fill: rgb("{muted}"), "Exact values and benchmark provenance remain in the adjacent tables.")'
    ]
    return "\n".join(lines) + "\n"


def build(output, font_file):
    """Retain sources and SVGs; never copy system font binaries into the repo."""
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    if not font_file.is_file():
        raise FileNotFoundError(f"The macOS website font is required: {font_file}")
    plots = load(ROOT)
    output.mkdir(parents=True, exist_ok=True)
    receipt = {
        "renderer": "Typst 0.15.1 / Fletcher 0.6.0",
        "font": "SF NS",
        "font_sha256": hashlib.sha256(font_file.read_bytes()).hexdigest(),
        "font_note": "Matches macOS system-ui; other operating systems select different website fonts.",
        "plots": [asdict(plot) for plot in plots],
        "files": {},
    }
    version = subprocess.check_output(["typst", "--version"], text=True)
    if not version.startswith("typst 0.15.1 "):
        raise ValueError(f"Expected Typst 0.15.1, got {version.strip()}")
    with tempfile.TemporaryDirectory(prefix="fletcher-fonts-") as temporary:
        fonts = Path(temporary)
        for weight in (400, 700):
            font = TTFont(font_file)
            instantiateVariableFont(
                font, {"wdth": 100, "opsz": 17, "GRAD": 400, "wght": weight}, inplace=True
            ).save(fonts / f"system-{weight}.ttf")
        for plot in plots:
            for theme in ("light", "dark"):
                source = output / f"{plot.slug}-{theme}.typ"
                source.write_text(render(plot, theme))
                svg = source.with_suffix(".svg")
                result = subprocess.run(
                    [
                        "typst",
                        "compile",
                        "--ignore-system-fonts",
                        "--font-path",
                        str(fonts),
                        str(source),
                        str(svg),
                    ],
                    capture_output=True,
                    text=True,
                    check=True,
                )
                if result.stderr.strip():
                    raise ValueError(f"Typst warning/error: {result.stderr}")
                inline_glyphs(svg)
                for path in (source, svg):
                    receipt["files"][path.name] = hashlib.sha256(path.read_bytes()).hexdigest()
    (output / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "docs/assets/fletcher")
    parser.add_argument("--font-file", type=Path, default=Path("/System/Library/Fonts/SFNS.ttf"))
    args = parser.parse_args()
    build(args.output, args.font_file)
