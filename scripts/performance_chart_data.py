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
    _, pipeline, date = table(readme, "Shared dataset pipeline")
    labels = tuple(row[0].replace(" → ", " →\n") for row in pipeline)
    plots = []
    for metric, unit, columns in (("time", "seconds", (1, 2)), ("memory", "MiB", (4, 5))):
        plots.append(
            Plot(
                f"pipeline-{metric}",
                f"Shared dataset pipeline — {metric}",
                f"Recorded {date} · historical trio cohort, including an unpublished facade",
                unit,
                labels,
                tuple(
                    (name, tuple(positive(row[column]) for row in pipeline))
                    for name, column in zip(
                        ("Original Python trio", "Recorded turbo trio"), columns, strict=True
                    )
                ),
            )
        )
    header, iso, date = table(readme, "Graph isomorphism")
    plots.append(
        Plot(
            "isomorphism",
            "Graph isomorphism",
            f"Recorded {date} · turbo local release build",
            "milliseconds",
            tuple(row[0] for row in iso),
            tuple(
                (name, tuple(positive(row[column]) for row in iso))
                for name, column in ((header[2].removesuffix(" (ms)"), 2), ("Turbo local build", 3))
            ),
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
                f"Recorded {data['date']} · 100,000 triples · candidate is not a published release",
                unit,
                ("Text (str)", "UTF-8 bytes"),
                series,
            )
        )
    return plots
