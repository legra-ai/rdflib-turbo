"""Read chart values from published benchmark tables and original measurements."""

import json
import math
import re
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Plot:
    slug: str
    title: str
    subtitle: str
    unit: str
    labels: tuple[str, ...]
    series: tuple[tuple[str, tuple[float, ...]], ...]
    measured_on: str
    facets: bool = False


def positive(value):
    if isinstance(value, bool):
        raise ValueError("A measurement cannot be a boolean")
    number = float(str(value).replace("**", "").replace(",", ""))
    if not math.isfinite(number) or number <= 0:
        raise ValueError("Chart measurements must be finite and positive")
    return number


def table(readme, heading):
    marker = f"### {heading}\n"
    if marker not in readme:
        raise ValueError(f"Benchmark section missing: {heading}")
    section = readme.split(marker, 1)[1].split("\n### ", 1)[0]
    rows = [
        tuple(cell.strip() for cell in line.strip("|").split("|"))
        for line in section.splitlines()
        if line.startswith("|") and not line.startswith("| ---")
    ]
    date = re.search(r"Measured \*\*([^*]+)\*\*", section)
    if len(rows) < 2 or date is None:
        raise ValueError(f"Benchmark table or measurement date missing: {heading}")
    return rows[0], rows[1:], date[1]


def load(root: Path):
    readme = (root / "README.md").read_text(encoding="utf-8")
    evidence = json.loads((root / "docs/benchmarks/published-trio-2026-12-04.json").read_text())
    pipeline = [row for row in evidence["rows"] if row["contract"] == "pipeline"]
    modes = {"pipeline_rdfs": "RDFS", "pipeline_owlrl": "OWL-RL"}
    labels = tuple(f"{modes[row['case']]} · {row['nodes']:,} nodes" for row in pipeline)
    plots = []
    for metric, unit, field, divisor, caption in (
        (
            "time",
            "milliseconds",
            "median_ns",
            1e6,
            "Elapsed time to load RDF, infer facts and check SHACL shapes.",
        ),
        (
            "cpu",
            "CPU milliseconds",
            "median_cpu_ns",
            1e6,
            "CPU time across all process threads for the same operation.",
        ),
        (
            "memory",
            "MiB",
            "median_peak_rss_bytes",
            2**20,
            "Whole-process peak memory, including imports and retained results.",
        ),
    ):
        plots.append(
            Plot(
                f"pipeline-{metric}",
                "Load → infer → validate — "
                + {"time": "elapsed time", "cpu": "CPU time", "memory": "peak memory"}[metric],
                caption,
                unit,
                labels,
                tuple(
                    (name, tuple(positive(row["values"][arm][field]) / divisor for row in pipeline))
                    for name, arm in zip(
                        ("Original Python packages", "Turbo packages"),
                        ("python-reference", "published-trio"),
                        strict=True,
                    )
                ),
                evidence["date"].split("T", 1)[0],
            )
        )
    header, iso, date = table(readme, "Graph isomorphism")
    plots.append(
        Plot(
            "isomorphism",
            "Graph isomorphism",
            "Time to compare equivalent graphs; each case has its own linear axis.",
            "milliseconds",
            tuple(row[0] for row in iso),
            tuple(
                (name, tuple(positive(row[column]) for row in iso))
                for name, column in ((header[2].removesuffix(" (ms)"), 2), ("Turbo local build", 3))
            ),
            date,
            True,
        )
    )
    data = json.loads((root / "docs/benchmarks/nt-2026-10-23.json").read_text())
    values = {}
    for row in data["rows"]:
        key = row["total_triples"], row["output"], row["arm"]
        if key in values:
            raise ValueError(f"Duplicate benchmark measurement: {key}")
        values[key] = row
    for metric, unit, field in (
        ("time", "milliseconds", "median_wall_ms"),
        ("memory", "MB (decimal)", "median_peak_rss_mb"),
    ):
        series = tuple(
            (
                data["arms"][arm]["package"],
                tuple(positive(values[100000, output, arm][field]) for output in ("str", "utf8")),
            )
            for arm in ("python", "prior", "candidate")
        )
        plots.append(
            Plot(
                f"serialization-{metric}",
                f"N-Triples serialization — {metric}",
                "100,000 triples; original, earlier turbo release and candidate build.",
                unit,
                ("Text (str)", "UTF-8 bytes"),
                series,
                data["date"],
            )
        )
    return plots
