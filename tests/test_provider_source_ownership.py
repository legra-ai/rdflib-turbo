"""The sole native provider owns and measures all of its engine sources."""

import importlib.util
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def test_native_engine_and_bindings_are_local_workspace_crates():
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    for name, path in (
        ("pyshacl-turbo-engine", "crates/engine"),
        ("shacl-bindings", "crates/python"),
        ("turbo-store", "crates/turbo-store"),
        ("turbo-conformance", "crates/conformance"),
        ("turbo-rdf-io", "crates/rdf-io"),
        ("turbo-forks", "crates/forks"),
    ):
        dependency = manifest["dependencies"][name]
        assert dependency.get("path") == path
        assert not {"git", "rev", "branch", "tag"}.intersection(dependency)
        assert path in manifest["workspace"]["members"]
        assert (ROOT / path / "src/lib.rs").is_file()
    assert manifest["patch"]["crates-io"]["fancy-regex"] == {"path": "vendor/fancy-regex-0.20.0"}


def test_provider_coverage_includes_the_engine_and_binding_source_files():
    spec = importlib.util.spec_from_file_location(
        "provider_native_coverage", ROOT / "scripts/native_coverage.py"
    )
    coverage = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(coverage)
    measured = coverage.owned_sources(ROOT)
    for root in (
        ROOT / "crates/engine/src",
        ROOT / "crates/python/src",
        ROOT / "crates/turbo-store/src",
        ROOT / "crates/conformance/src",
        ROOT / "crates/rdf-io/src",
        ROOT / "crates/forks/src",
    ):
        assert root.is_dir()
        expected = {
            path.relative_to(ROOT).as_posix()
            for path in root.rglob("*.rs")
            if not path.name.endswith(("_tests.rs", "-tests.rs")) and path.name != "tests.rs"
        }
        assert expected
        assert expected.issubset(measured)


def test_shared_binding_crate_cannot_build_a_second_extension_or_enable_abi3():
    manifest = tomllib.loads((ROOT / "crates/python/Cargo.toml").read_text())
    assert manifest["lib"]["crate-type"] == ["rlib"]
    assert manifest["lib"]["name"] == "shacl_bindings"
    assert "standalone" not in manifest.get("features", {})
    assert not any("abi3" in str(value) for value in manifest.values())


def test_no_module_uses_an_oxigraph_parser():
    # ADR 0093. The oxigraph dependency links its parsers and serializers for tests only.
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    for dependency in (
        manifest["dependencies"]["oxigraph"],
        manifest["workspace"]["dependencies"]["oxigraph"],
    ):
        assert dependency["default-features"] is False
        assert "document-io" not in dependency["features"]
    parser = re.compile(r"\b(oxigraph::io|oxttl|oxrdfio|oxjsonld|oxrdfxml)\b")
    users = {
        path.relative_to(ROOT).as_posix()
        for source in (ROOT / "src", *(ROOT / "crates").glob("*/src"))
        for path in source.rglob("*.rs")
        if not path.name.endswith("tests.rs") and parser.search(path.read_text(encoding="utf-8"))
    }
    assert users == set()
