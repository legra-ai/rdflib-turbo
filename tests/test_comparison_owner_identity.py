"""Current comparison identity is owned by the exact archived engine and all seven forks."""

import copy
import importlib.util
import json
from pathlib import Path
from types import SimpleNamespace

import pytest


def load(name):
    path = Path(__file__).resolve().parents[1] / "scripts" / (name + ".py")
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture
def owner(tmp_path):
    path = Path(__file__).with_name("comparison_owner_fixture.py")
    spec = importlib.util.spec_from_file_location("owner_fixture", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.make_owner(tmp_path)


def test_archive_local_owner_matches_the_proven_independent_vector(owner):
    result = load("comparison_identity").derive(owner["source"], owner["metadata"])
    assert result["engine_source"] == "crates/engine"
    assert result["engine_source_count"] == 2
    assert len(result["dependency_fingerprints"]) == 7
    assert "fancy-regex" in result["dependency_fingerprints"]
    assert "engine_revision" not in result
    assert (
        result["engine_fingerprint"]
        == "94c963638fea96add80218f718a80daea1142525a19e3e6adeeedcecb245481b"
    )


@pytest.mark.parametrize("role", ("engine", "fancy-regex"))
@pytest.mark.parametrize("tamper", ("external", "different-owned-path", "missing"))
def test_resolved_packages_must_match_the_declared_archive_owner(owner, role, tamper):
    metadata = copy.deepcopy(owner["metadata"])
    package = next(p for p in metadata["packages"] if p["id"] == role)
    if tamper == "external":
        package["source"] = "git+https://example.invalid/substitute#" + "a" * 40
    elif tamper == "different-owned-path":
        package["manifest_path"] = str(owner["source"] / "vendor/substitute/Cargo.toml")
    else:
        metadata["packages"].remove(package)
    with pytest.raises(ValueError):
        load("comparison_identity").derive(owner["source"], metadata)


def test_declared_engine_path_cannot_disagree_with_the_resolved_package(owner):
    manifest = owner["source"] / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace('path="crates/engine"', 'path="other-engine"'))
    with pytest.raises(ValueError):
        load("comparison_identity").derive(owner["source"], owner["metadata"])


def test_complete_engine_implementation_is_mandatory(owner):
    (owner["source"] / "crates/engine/src/omitted.rs").write_text("pub fn omitted() {}\n")
    with pytest.raises(ValueError, match="complete engine"):
        load("comparison_identity").derive(owner["source"], owner["metadata"])


def test_seventh_fork_bytes_and_semantic_features_are_bound(owner):
    helper = load("comparison_identity")
    original = helper.derive(owner["source"], owner["metadata"])
    path = owner["source"] / "vendor/fancy-regex-0.1.0/src/lib.rs"
    raw = path.read_bytes()
    path.write_bytes(raw + b"// changed matcher\n")
    assert (
        helper.derive(owner["source"], owner["metadata"])["engine_fingerprint"]
        != original["engine_fingerprint"]
    )
    path.write_bytes(raw)
    node = next(
        node for node in owner["metadata"]["resolve"]["nodes"] if node["id"] == "fancy-regex"
    )
    node["features"].reverse()
    assert helper.derive(owner["source"], owner["metadata"]) == original
    node["features"].append("future-semantic")
    assert (
        helper.derive(owner["source"], owner["metadata"])["engine_fingerprint"]
        != original["engine_fingerprint"]
    )


def test_resolved_sdk_lock_changes_format_two_identity(owner):
    root = owner["source"]
    revision = root / "crates/engine/src/revision.rs"
    revision.write_text("pub const FINGERPRINT_FORMAT: u8 = 2;\n" + revision.read_text())
    lock = root / "Cargo.lock"
    lock.write_text("version=4\n# sdk 6.5.20\n")
    helper = load("comparison_identity")
    original = helper.derive(root, owner["metadata"])
    lock.write_text("version=4\n# sdk 6.5.21\n")
    assert (
        helper.derive(root, owner["metadata"])["engine_fingerprint"]
        != original["engine_fingerprint"]
    )
    lock.write_bytes(b"version=4\r\n# sdk 6.5.20\r\n")
    assert helper.derive(root, owner["metadata"]) == original


def test_unknown_identity_format_fails_before_measurement(owner):
    revision = owner["source"] / "crates/engine/src/revision.rs"
    revision.write_text("pub const FINGERPRINT_FORMAT: u8 = 3;\n" + revision.read_text())
    with pytest.raises(ValueError, match="fingerprint format"):
        load("comparison_identity").derive(owner["source"], owner["metadata"])


def test_features_that_only_tests_enable_are_not_part_of_the_wheel(owner, monkeypatch):
    # rdflib-turbo's dev-dependencies turn on oxigraph's document-io; no wheel has it.
    helper = load("comparison_identity")
    wheel = helper.derive(owner["source"], owner["metadata"])
    resolved = copy.deepcopy(owner["metadata"])
    nodes = {node["id"]: node for node in resolved["resolve"]["nodes"]}
    nodes["oxigraph"]["features"] = ["document-io", *nodes["oxigraph"]["features"]]
    nodes["model"]["features"] = ["unused-by-the-wheel"]
    commands = []

    def cargo(command, **options):
        commands.append(command)
        assert options["cwd"] == owner["source"] and options["check"]
        assert command[command.index("--features") + 1] == "abi3,persistence"
        if command[1] == "metadata":
            assert command[command.index("--filter-platform") + 1] == "x86_64-unknown-linux-gnu"
            return SimpleNamespace(stdout=json.dumps(resolved))
        assert command[command.index("--edges") + 1] == "normal,build"
        assert command[command.index("--target") + 1] == "x86_64-unknown-linux-gnu"
        lines = [
            f"{name} v0.1.0 ({owner['source']}/vendor/{name}-0.1.0)|semantic,std{repeated}"
            for name in helper.FORKS
            for repeated in ("", " (*)")
        ]
        return SimpleNamespace(stdout="\n".join(["", *lines, "pyshacl-turbo-engine v0.7.0|"]))

    monkeypatch.setattr(helper.subprocess, "run", cargo)
    metadata = helper.compiled_metadata(
        owner["source"], "x86_64-unknown-linux-gnu", ["abi3", "persistence"]
    )
    assert [command[1] for command in commands] == ["metadata", "tree"]
    assert helper.derive(owner["source"], resolved) != wheel
    assert helper.derive(owner["source"], metadata) == wheel
    # A package the wheel does not compile keeps what cargo resolved.
    assert nodes["model"] in metadata["resolve"]["nodes"]
