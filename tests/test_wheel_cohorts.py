"""Partition expensive interpreter jobs while preserving the exact global inventory."""

import importlib.util
import sys
import tomllib
import types
from collections import Counter
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
VERSIONS = ("3.11", "3.12", "3.13", "3.14", "3.15")
TARGETS = {
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
}


def wheel_job(name="wheels", following="wheel-tests"):
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    return workflow.split(f"\n  {name}:\n", 1)[1].split(f"\n  {following}:\n", 1)[0]


def policy():
    spec = importlib.util.spec_from_file_location(
        "cohort_policy", ROOT / "scripts/release_wheel_policy.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.select(tomllib.loads((ROOT / "pyproject.toml").read_text()))


def cohorts():
    return policy()["matrix"]["include"]


def test_cohorts_cover_every_platform_interpreter_pair_exactly_once():
    rows = cohorts()
    actual = Counter(
        (row["target"], version)
        for row in rows
        for version in row["python-versions"].strip("'\"").split()
    )
    assert actual == Counter((target, version) for target in TARGETS for version in VERSIONS)
    assert len(rows) == 4
    assert all(sum(row["target"] == target for row in rows) == 1 for target in TARGETS)
    artifacts = [row["artifact"] for row in rows]
    assert len(artifacts) == len(set(artifacts))
    assert all(artifact.startswith("release-wheel-") for artifact in artifacts)
    job = wheel_job()
    assert "uv python install ${{ matrix.python-versions }}" in job
    assert "uv build --wheel --python 3.11" in job
    assert "timeout-minutes: 90" in job
    assert "macos-15-intel" not in job


def test_every_pair_is_tested_in_a_job_of_its_own_on_the_platform_that_built_the_wheel():
    builds = {row["target"]: row for row in cohorts()}
    rows = policy()["test-matrix"]["include"]
    assert Counter((row["target"], row["python-versions"]) for row in rows) == Counter(
        (target, version) for target in TARGETS for version in VERSIONS
    )
    for row in rows:
        build = builds[row["target"]]
        assert row == {
            "os": build["os"],
            "target": build["target"],
            "python-versions": row["python-versions"],
            "untested": build["untested"],
        }
    job = wheel_job("wheel-tests", "tested-wheels")
    assert "needs: [prepare, wheels]" in job
    assert "matrix: ${{ fromJSON(needs.prepare.outputs.wheel-test-matrix) }}" in job
    assert "uv python install ${{ matrix.python-versions }}" in job
    assert "scripts/test_wheel.py --python-versions ${{ matrix.python-versions }}" in job
    # A failure on one version, or in one build, doesn't hide the results of the others.
    assert "fail-fast: false" in job
    assert "!cancelled() && needs.wheels.result != 'skipped'" in job
    # But then no wheel gets the name that a release takes.
    tested = wheel_job("tested-wheels", "native-coverage")
    assert "needs: [prepare, wheels, wheel-tests]" in tested
    assert "cancelled()" not in tested
    assert "always()" not in tested


def test_aggregate_requires_every_cohort_and_exact_complete_release_inventory():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    aggregate = workflow.split("\n  test:\n", 1)[1].split("\n  publish:\n", 1)[0]
    needs = "prepare, verify, sdist, wheels, wheel-tests, tested-wheels, native-coverage"
    assert f"needs: [{needs}, documentation]" in aggregate
    assert "if: always()" in aggregate
    # test_published_release.py checks which results it accepts.
    assert "RESULTS: ${{ toJSON(needs) }}" in aggregate
    assert "python scripts/published_release.py require" in aggregate
    assert "pattern: release-*" in aggregate
    assert "python scripts/release_packages.py check-build" in aggregate
    assert workflow.count("\n  publish:\n") == 1


def driver(monkeypatch):
    monkeypatch.syspath_prepend(str(ROOT / "scripts"))
    spec = importlib.util.spec_from_file_location(
        "cohort_wheel_driver", ROOT / "scripts/test_wheel.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.yaml_checker = lambda: types.SimpleNamespace(
        verify=lambda owner, authority: {
            "wheel": Path(authority).parent / "pyyaml-0.0.0-py3-none-any.whl",
            "record": {},
        }
    )
    return module


def wheels(directory, versions):
    path = directory / "rdflib_turbo-0.2.0a1-cp311-abi3-macosx_11_0_x86_64.whl"
    path.touch()
    return dict.fromkeys(versions, path)


@pytest.mark.parametrize("versions", (VERSIONS[:3], VERSIONS[3:]))
def test_explicit_cohort_selects_and_tests_every_matching_pair(tmp_path, monkeypatch, versions):
    module = driver(monkeypatch)
    expected = wheels(tmp_path, versions)
    selected = module.select_wheels(tmp_path, "0.2.0a1", versions=versions)
    assert selected == expected
    called = []
    monkeypatch.setattr(
        module,
        "test_installed_wheel",
        lambda path, version, facade, owl, yaml: called.append((path, version, facade, owl)),
    )
    facade = tmp_path / "pyshacl_turbo-0.7.0-py3-none-any.whl"
    owl = tmp_path / "owlrl_turbo-0.1.0a3-py3-none-any.whl"
    monkeypatch.setattr(module, "prefetch_test_dependencies", lambda: None)
    module.test_matrix(selected, facade, owl, tmp_path / "yaml-inputs.json", versions=versions)
    assert called == [(expected[version], version, facade, owl) for version in versions]


@pytest.mark.parametrize("versions", ((), ("3.10",), ("3.11", "3.11"), ("3.15", "3.11")))
def test_invalid_cohort_fails_before_testing(tmp_path, monkeypatch, versions):
    with pytest.raises(ValueError):
        driver(monkeypatch).select_wheels(tmp_path, "0.2.0a1", versions=versions)


def test_missing_and_additional_platform_archives_are_hard_errors(tmp_path, monkeypatch):
    module = driver(monkeypatch)
    with pytest.raises(ValueError):
        module.select_wheels(tmp_path, "0.2.0a1", versions=VERSIONS[:3])
    wheels(tmp_path, VERSIONS)
    (tmp_path / "rdflib_turbo-0.2.0a1-cp311-abi3-win_amd64.whl").touch()
    with pytest.raises(ValueError):
        module.select_wheels(tmp_path, "0.2.0a1", versions=VERSIONS[:1])


def test_main_accepts_an_explicit_cohort_without_weakening_the_default(tmp_path, monkeypatch):
    module = driver(monkeypatch)
    (tmp_path / "dist").mkdir()
    expected = wheels(tmp_path / "dist", VERSIONS[3:])
    (tmp_path / "pyproject.toml").write_text('[project]\nversion = "0.2.0a1"\n')
    monkeypatch.setattr(module, "ROOT", tmp_path)
    facade = tmp_path / "pyshacl_turbo-0.7.0-py3-none-any.whl"
    owl = tmp_path / "owlrl_turbo-0.1.0a3-py3-none-any.whl"
    monkeypatch.setattr(module, "require_facade_wheel", lambda path: path)
    monkeypatch.setattr(module, "require_owlrl_wheel", lambda path: path)
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "test_wheel.py",
            "--shacl-wheel",
            str(facade),
            "--owlrl-wheel",
            str(owl),
            "--yaml-authority",
            str(tmp_path / "yaml-inputs.json"),
            "--python-versions",
            *VERSIONS[3:],
        ],
    )
    called = []
    monkeypatch.setattr(
        module,
        "test_installed_wheel",
        lambda path, version, facade, owl, yaml: called.append((path, version, facade, owl)),
    )
    monkeypatch.setattr(module, "prefetch_test_dependencies", lambda: None)
    module.main()
    assert called == [(expected[version], version, facade, owl) for version in VERSIONS[3:]]
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "test_wheel.py",
            "--shacl-wheel",
            str(facade),
            "--owlrl-wheel",
            str(owl),
            "--yaml-authority",
            str(tmp_path / "yaml-inputs.json"),
        ],
    )
    called.clear()
    module.main()
    assert called == [(expected[VERSIONS[3]], version, facade, owl) for version in VERSIONS]


def test_host_dependency_preflight_runs_once_before_any_wheel_acceptance(tmp_path, monkeypatch):
    module = driver(monkeypatch)
    selected = wheels(tmp_path, VERSIONS[:3])
    calls = []
    monkeypatch.setattr(module, "prefetch_test_dependencies", lambda: calls.append("locked-fetch"))
    monkeypatch.setattr(
        module,
        "test_installed_wheel",
        lambda wheel, version, facade, owl, yaml: calls.append(version),
    )
    module.test_matrix(
        selected,
        tmp_path / "facade.whl",
        tmp_path / "owl.whl",
        tmp_path / "yaml-inputs.json",
        versions=VERSIONS[:3],
    )
    assert calls == ["locked-fetch", *VERSIONS[:3]]
