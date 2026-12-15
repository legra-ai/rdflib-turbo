"""The provider declares every Python package imported during test collection."""

import tomllib
from pathlib import Path

from packaging.requirements import Requirement

ROOT = Path(__file__).resolve().parents[1]


def test_published_owl_test_dependency_is_explicit_without_a_third_source_override():
    manifest = tomllib.loads((ROOT / "pyproject.toml").read_text())
    assert "owlrl-turbo" not in manifest["tool"]["uv"]["sources"]
    lock = tomllib.loads((ROOT / "uv.lock").read_text())
    (owl,) = [row for row in lock["package"] if row["name"] == "owlrl-turbo"]
    assert owl["source"] == {"registry": "https://pypi.org/simple"}
    for declarations in (
        manifest["project"]["optional-dependencies"]["test"],
        manifest["dependency-groups"]["coverage"],
    ):
        requirements = [Requirement(value) for value in declarations]
        (requirement,) = [value for value in requirements if value.name == "owlrl-turbo"]
        assert requirement.url is None
        assert requirement.marker is None
        # Compatible declarations admit upgrades; the lock records the selected
        # registry release. Neither declaration may force a historical release.
        operators = {specifier.operator for specifier in requirement.specifier}
        assert not operators.intersection({"==", "==="})
        assert operators.intersection({">=", "~="})
        assert operators.intersection({"<", "~="})
        assert requirement.specifier.contains(owl["version"], prereleases=True)
