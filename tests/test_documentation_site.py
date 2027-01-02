"""Public documentation must retain measured evidence and stable coverage URLs."""

import importlib.util
import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]


def module(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / f"{name}.py")
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


def test_documentation_assembly_preserves_reports_and_badge_endpoints(tmp_path):
    coverage = tmp_path / "coverage"
    coverage.mkdir()
    (coverage / "index.html").write_text(
        '<img src="rust-lines.svg"><a href="reports/html/index.html">Rust</a>'
    )
    (coverage / "rust-lines.svg").write_text("measured badge")
    (coverage / "rust-lines.json").write_text('{"message":"94.3%"}')
    reports = coverage / "reports" / "html"
    reports.mkdir(parents=True)
    (reports / "index.html").write_text("original measured report")
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "index.html").write_text("GraphArch home")
    (docs / "search-index.json").write_text("[]")
    (docs / "performance").mkdir()
    (docs / "performance" / "index.html").write_text("dated measurements")

    module("documentation_site").assemble(docs, coverage)

    assert (coverage / "index.html").read_text() == "GraphArch home"
    assert (coverage / "rust-lines.json").read_text() == '{"message":"94.3%"}'
    assert (coverage / "rust-lines.svg").read_text() == "measured badge"
    assert (reports / "index.html").read_text() == "original measured report"
    landing = (coverage / "coverage/index.html").read_text()
    assert 'src="../rust-lines.svg"' in landing
    assert 'href="../reports/html/index.html"' in landing
    assert (coverage / "performance/index.html").is_file()
    assert (coverage / "search-index.json").read_text() == "[]"


def test_documentation_cannot_replace_measurement_paths(tmp_path):
    docs, coverage = tmp_path / "docs", tmp_path / "coverage"
    docs.mkdir()
    coverage.mkdir()
    (docs / "reports").mkdir()
    (docs / "index.html").write_text("home")
    (coverage / "index.html").write_text("coverage")
    with pytest.raises(ValueError, match="reserved"):
        module("documentation_site").assemble(docs, coverage)
    assert (coverage / "index.html").read_text() == "coverage"


def test_site_source_has_performance_first_and_does_not_publish_private_plans(tmp_path):
    output = tmp_path / "source"
    module("docs_source").build(output)
    performance = (output / "performance.md").read_text()
    readme = (ROOT / "README.md").read_text()
    section = readme.split("## Performance\n", 1)[1].split("\n## ", 1)[0]
    for measurement in re.findall(r"Measured \*\*[^*]+\*\*", section):
        assert measurement in performance
    assert "nav_order: 2" in performance
    assert (
        'parent: "Architecture decisions"'
        in next(output.glob("reference-adr-0001-*.md")).read_text()
    )
    assert not list(output.glob("*plans*"))
    assert not list(output.glob("*parity-evidence*"))
    with pytest.raises(FileExistsError):
        module("docs_source").build(output)


def test_source_uses_grapharch_repository_discovery_without_a_generic_profile(tmp_path):
    output = tmp_path / "source"
    module("docs_source").build(output)
    assert (output / "pyproject.toml").read_bytes() == (ROOT / "pyproject.toml").read_bytes()
    assert (output / "README.md").is_file()
    for license_file in ("LICENSE-MIT", "LICENSE-APACHE"):
        assert (output / license_file).read_bytes() == (ROOT / license_file).read_bytes()
    assert not (output / "grapharch.ttl").exists()
    # The published website reads the list of repositories for its menu; the check in CI stays offline.
    commands = {
        "grapharch.yml": "grapharch build --strict",
        "ci.yml": "grapharch build --offline --strict",
    }
    for workflow, command in commands.items():
        text = (ROOT / ".github/workflows" / workflow).read_text()
        assert command in text
        assert "grapharch publication build-site" not in text


def test_home_links_each_companion_project_to_its_documentation(tmp_path):
    output = tmp_path / "source"
    module("docs_source").build(output)
    home = (output / "README.md").read_text()
    for name in ("rdflib-turbo", "owlrl-turbo", "pyshacl-turbo"):
        assert re.search(rf"\[{name}\]\(https://[^)]+\)", home), name


def test_a_link_to_another_section_of_the_readme_leads_to_its_page(tmp_path):
    output = tmp_path / "docs"
    module("docs_source").build(output)
    assert "(untrusted-sparql.md)" in (output / "graphs.md").read_text(encoding="utf-8")
    title = "# Queries and updates from others"
    assert title in (output / "untrusted-sparql.md").read_text(encoding="utf-8")


def test_architecture_image_is_pinned_to_the_documentation_checkout(tmp_path):
    output = tmp_path / "source"
    module("docs_source").build(output)
    storage = (output / "storage.md").read_text()
    assert "(assets/architecture.svg)" in storage
    assert "raw.githubusercontent.com" not in storage
    assert (output / "assets/architecture.svg").read_bytes() == (
        ROOT / "crates/engine/src/architecture.svg"
    ).read_bytes()
