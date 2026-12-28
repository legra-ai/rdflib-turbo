"""Assemble the GraphArch source from the authoritative README and public docs."""

import argparse
import json
import re
import shutil
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "https://github.com/legra-ai/rdflib-turbo/blob/main/"
ARCHITECTURE_IMAGE = "crates/engine/src/architecture.svg"
SECTIONS = (
    ("Performance", "performance", None),
    ("Overview", "getting-started", "Getting started"),
    ("Drop-in for `import rdflib`", "compatibility", "RDFLib compatibility"),
    ("RDFLib Graph and dataset facades", "graphs", "Graphs and datasets"),
    ("Transactional storage", "storage", "Transactional storage"),
    ("Inference and SHACL", "companions", "Inference and validation"),
    ("Queries and updates from others", "untrusted-sparql", None),
    ("Development", "development", "Development"),
)
# Links within the README that lead to another page of the site.
ANCHORS = {
    "#" + heading.lower().replace(" ", "-"): f"{slug}.md"
    for heading, slug, _ in SECTIONS
    if heading.replace(" ", "").isalpha()
}
CHARTS = {
    "Load, infer and validate": (
        ("pipeline-time", "Time to load RDF, infer facts and validate SHACL; lower is better"),
        (
            "pipeline-cpu",
            "CPU time across all process threads for loading, inference and validation",
        ),
        ("pipeline-memory", "Peak memory while loading, inferring and validating; lower is better"),
    ),
    "Graph isomorphism": (
        (
            "isomorphism",
            "Recorded RDFLib and turbo graph isomorphism times, with independent linear axes",
        ),
    ),
    "Historical measurements and provenance": (
        (
            "serialization-time",
            "Recorded N-Triples times, including the slower older turbo release",
        ),
        ("serialization-memory", "Recorded N-Triples whole-process peak memory in decimal MB"),
    ),
}


def performance_charts(body):
    for heading, charts in CHARTS.items():
        marker = f"### {heading}\n"
        if marker not in body:
            raise ValueError(f"Chart section missing: {heading}")
        images = "\n\n".join(
            f"![{alt}](assets/performance/{name}-{theme}.svg){{.only-{theme}}}"
            for name, alt in charts
            for theme in ("light", "dark")
        )
        body = body.replace(marker, marker + "\n" + images + "\n\n", 1)
    return body


def rewrite_links(text, original):
    """Keep source-relative evidence links valid after moving into the site tree."""

    def replace(match):
        destination = match[2]
        if match[1].startswith("![") and destination == (
            "https://raw.githubusercontent.com/legra-ai/rdflib-turbo/main/" + ARCHITECTURE_IMAGE
        ):
            return f"{match[1]}(assets/architecture.svg)"
        if original == ROOT / "README.md" and destination in ANCHORS:
            return f"{match[1]}({ANCHORS[destination]})"
        if urlsplit(destination).scheme or destination.startswith(("#", "//")):
            return match[0]
        path, separator, fragment = destination.partition("#")
        resolved = (original.parent / path).resolve()
        relative = resolved.relative_to(ROOT).as_posix()
        if match[1].startswith("![") and relative.startswith("docs/assets/fletcher/"):
            return f"{match[1]}({relative.removeprefix('docs/')})"
        target = REPOSITORY + relative + (separator + fragment if separator else "")
        return f"{match[1]}({target})"

    return re.sub(r"(!?\[[^\]]*\])\(([^\s)]+)\)", replace, text)


def page(output, slug, title, body, order, parent=None):
    metadata = {
        "title": title,
        "nav_order": order,
        "permalink": "/" if slug == "index" else f"/{slug}/",
        "grapharch": {"subject": f"urn:rdflib-turbo:docs:{slug}"},
    }
    if parent:
        metadata["parent"] = parent
    # JSON values are also YAML; no extra package or platform-specific serializer is needed.
    frontmatter = "\n".join(f"{key}: {json.dumps(value)}" for key, value in metadata.items())
    filename = "README.md" if slug == "index" else f"{slug.replace('/', '-')}.md"
    (output / filename).write_text(f"---\n{frontmatter}\n---\n\n{body.strip()}\n", encoding="utf-8")


def build(output):
    output = output.resolve()
    if output.exists():
        raise FileExistsError(f"Use a fresh documentation source directory: {output}")
    output.mkdir(parents=True)
    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    sections = dict(re.findall(r"^## ([^\n]+)\n(.*?)(?=^## |\Z)", readme, re.M | re.S))
    page(
        output,
        "index",
        "rdflib-turbo",
        """# rdflib-turbo

Native RDF datasets, parsing and SPARQL for Python, with RDFLib-compatible APIs.
The companion projects [rdflib-turbo](https://legra-ai.github.io/rdflib-turbo/),
[owlrl-turbo](https://github.com/legra-ai/owlrl-turbo/blob/main/README.md) and
[pyshacl-turbo](https://github.com/legra-ai/pyshacl-turbo/blob/main/README.md)
share a native dataset through parsing, inference and validation.

## Start with the measurements

[Performance](performance.md) presents measured time and memory comparisons,
including exact versions, dates, fixtures and reproduction links. These are
finite measurements, not a promise that every workload is faster.

## Use the library

- [Getting started](getting-started.md): install with uv and run your first query.
- [RDFLib compatibility](compatibility.md): imports, aliases and the migration contract.
- [Graphs and datasets](graphs.md): graph views, queries and exact RDF terms.
- [Transactional storage](storage.md): native persistence and transactions.
- [Inference and validation](companions.md): use the three companion projects together.
- [Queries and updates from others](untrusted-sparql.md): restrict what SPARQL can reach.

## Inspect the evidence

[Reference](reference.md) collects implementation notes, coverage and releases.
[Architecture decisions](architecture.md) records the accepted design contracts.
[Development](development.md) describes the native uv workflow and local checks.
""",
        1,
    )
    for order, (heading, slug, title) in enumerate(SECTIONS, 2):
        body = rewrite_links(sections[heading], ROOT / "README.md")
        if slug == "performance":
            body = performance_charts(body)
        page(output, slug, title or heading, f"# {title or heading}\n\n{body}", order)
    page(
        output,
        "reference",
        "Reference",
        """# Reference

The pages below retain the repository's public technical notes and their evidence.
Historical audits name their original versions; they do not certify the current release.

- [Live coverage reports](https://legra-ai.github.io/rdflib-turbo/coverage/)
- [Source and issues](https://github.com/legra-ai/rdflib-turbo)
- [Published releases](https://github.com/legra-ai/rdflib-turbo/releases)
- [Architecture decisions](architecture.md)
""",
        10,
    )
    page(
        output,
        "architecture",
        "Architecture decisions",
        "# Architecture decisions\n\n"
        "Accepted decisions define the implementation contracts. Dates and historical "
        "evidence belong to each original decision.\n",
        11,
    )
    documents = sorted((ROOT / "docs").glob("*.md"))
    documents += sorted((ROOT / "docs/benchmarks").glob("*.md"))
    documents += sorted((ROOT / "docs/adr").glob("*.md"))
    for order, source in enumerate(documents, 1):
        body = source.read_text(encoding="utf-8")
        if source.name == "release-notes.md":
            body = "# Historical alpha release notes\n\n" + body
        title = re.search(r"^# (.+)$", body, re.M)
        if title is None:
            raise ValueError(f"Public documentation needs a title: {source}")
        relative = source.relative_to(ROOT / "docs")
        parent = "Architecture decisions" if relative.parts[0] == "adr" else "Reference"
        slug = "reference/" + relative.with_suffix("").as_posix()
        page(output, slug, title[1], rewrite_links(body, source), order, parent)
    # Repository discovery selects GraphArch's standard software documentation shell.
    # Retain real package/license metadata rather than maintaining a second theme profile.
    for filename in ("pyproject.toml", "LICENSE-MIT", "LICENSE-APACHE"):
        shutil.copyfile(ROOT / filename, output / filename)
    shutil.copytree(ROOT / "docs/assets/fletcher", output / "assets/fletcher")
    shutil.copyfile(ROOT / ARCHITECTURE_IMAGE, output / "assets/architecture.svg")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    build(parser.parse_args().output)
