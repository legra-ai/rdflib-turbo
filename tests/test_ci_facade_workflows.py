"""Workflow callers supply the collector's mandatory immutable facade inputs."""

import os
import subprocess
import sys
import textwrap
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]


def formatter_code():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    verify = job(workflow, "verify", "test")
    assert "toolchain: ${{ steps.formatter.outputs.toolchain }}" in verify
    assert 'run: cargo "+${{ steps.formatter.outputs.toolchain }}" fmt --check' in verify
    step = verify.split("- id: formatter\n", 1)[1].split("\n      - uses:", 1)[0]
    return textwrap.dedent(step.split("run: |\n", 1)[1])


@pytest.mark.parametrize("selected", ["nightly-2026-11-07", "nightly-2026-11-08"])
def test_formatter_follows_the_prepared_source_including_release_replays(tmp_path, selected):
    (tmp_path / "rustfmt-toolchain").write_text(selected + "\n")
    output = tmp_path / "outputs"
    subprocess.run(
        [sys.executable, "-I", "-c", formatter_code()],
        cwd=tmp_path,
        env={**os.environ, "GITHUB_OUTPUT": str(output)},
        check=True,
    )
    assert output.read_text() == f"toolchain={selected}\n"


def test_invalid_prepared_formatter_is_a_hard_error(tmp_path):
    (tmp_path / "rustfmt-toolchain").write_text("nightly\nmalformed\n")
    output = tmp_path / "outputs"
    result = subprocess.run(
        [sys.executable, "-I", "-c", formatter_code()],
        cwd=tmp_path,
        env={**os.environ, "GITHUB_OUTPUT": str(output)},
        check=False,
        capture_output=True,
        text=True,
    )
    assert result.returncode != 0 and "Invalid prepared formatter" in result.stderr
    assert not output.exists()


def job(document, name, following):
    return document.split(f"\n  {name}:\n", 1)[1].split(f"\n  {following}:\n", 1)[0]


def test_prepare_creates_one_nonrelease_evidence_artifact():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    prepare = job(workflow, "prepare", "sdist")
    assert prepare.count("scripts/ci_facade.py prepare ") == 1
    assert "name: candidate-facade-evidence" in prepare
    assert "path: ${{ runner.temp }}/candidate-facade-evidence" in prepare
    steps = yaml.safe_load(workflow)["jobs"]["prepare"]["steps"]
    uploads = [
        step for step in steps if step.get("uses", "").startswith("actions/upload-artifact@")
    ]
    assert [step["with"]["name"] for step in uploads] == ["candidate-facade-evidence"]


def test_every_provider_wheel_job_verifies_the_shared_artifact_before_acceptance():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    assert "scripts/ci_facade.py" not in job(workflow, "wheels", "wheel-tests")
    wheels = job(workflow, "wheel-tests", "tested-wheels")
    assert "name: candidate-facade-evidence" in wheels
    assert "scripts/ci_facade.py consume" in wheels
    call = next(line for line in wheels.splitlines() if "scripts/test_wheel.py" in line)
    assert '--shacl-wheel "$SHACL_WHEEL"' in call
    assert '--owlrl-wheel "$OWLRL_WHEEL"' in call
    assert wheels.index("scripts/ci_facade.py consume") < wheels.index("scripts/test_wheel.py")
    assert "scripts/ci_facade.py prepare" not in wheels


def test_coverage_reuses_main_artifact_and_has_an_explicit_standalone_preparation_mode():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    delegated = job(workflow, "native-coverage", "verify")
    assert "facade-artifact: candidate-facade-evidence" in delegated
    native = (ROOT / ".github/workflows/native-coverage.yml").read_text()
    assert "facade-artifact:" in native
    assert "if: inputs['facade-artifact'] == ''" in native
    assert "if: inputs['facade-artifact'] != ''" in native
    assert native.count("scripts/ci_facade.py prepare ") == 1
    consume = next(line for line in native.splitlines() if "scripts/ci_facade.py consume" in line)
    assert "--owlrl" not in consume
    collector = next(line for line in native.splitlines() if "scripts/native_coverage.py" in line)
    for argument in (
        '--shacl-source "$SHACL_SOURCE"',
        '--shacl-wheel "$SHACL_WHEEL"',
        '--shacl-candidate-receipt "$SHACL_CANDIDATE_RECEIPT"',
        '--shacl-base-revision "$SHACL_BASE_REVISION"',
        '--owlrl-source "$OWLRL_SOURCE"',
        '--owlrl-wheel "$OWLRL_WHEEL"',
        '--owlrl-archive "$OWLRL_ARCHIVE"',
        '--owlrl-sha256 "$OWLRL_SHA256"',
    ):
        assert argument in collector
    assert "path: coverage-companion-owlrl" not in native


def test_verify_arranges_the_declared_peer_and_runs_only_the_dev_ruff_tools():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    verify = job(workflow, "verify", "test")
    assert "scripts/ci_facade.py consume" in verify
    assert "uv run --locked --only-group dev ruff check" in verify
    assert "uv run --locked --only-group dev ruff format --check" in verify
    assert "uv run --locked --extra test ruff" not in verify
    assert "scripts/ci_facade.py prepare" not in verify


def test_only_original_native_archives_are_selected_for_publication():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    publish = workflow.split("\n  publish:\n", 1)[1]
    assert "pattern: release-*" in publish
    assert "candidate-facade-evidence" not in publish
    assert "pending-packages/*" in publish


def test_downloaded_source_archive_stays_outside_the_frozen_provider_checkout():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    wheels = job(workflow, "wheels", "wheel-tests")
    download = wheels.split("name: release-sdist", 1)[1].split("- uses:", 1)[0]
    assert "path: ${{ runner.temp }}/release-source-dist" in download
    assert (
        'python -I -B scripts/extract_source.py --archive-directory "$RUNNER_TEMP/release-source-dist" --destination source-build'
        in wheels
    )
    assert "--python 3.13" in wheels
    assert "tar -" not in wheels
    assert "path: source-dist" not in download


def test_facade_preparation_launchers_use_the_yaml_authority_exact_interpreter():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    prepare = job(workflow, "prepare", "sdist")
    native = (ROOT / ".github/workflows/native-coverage.yml").read_text()
    for launcher in (prepare, native):
        assert "python-version: '3.13.18'" in launcher
        calls = [line for line in launcher.splitlines() if "scripts/ci_facade.py prepare " in line]
        assert len(calls) == 1
        assert "--python 3.13.18 python -B" in calls[0]
    declaration = [
        line for line in prepare.splitlines() if "ci_facade.py prepare-declaration" in line
    ]
    assert len(declaration) == 1
    assert "--python 3.13.18 python -B" in declaration[0]


def test_verify_installs_shared_python_before_embedded_native_tests():
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    verify = job(workflow, "verify", "test")
    setup = verify.index("uses: actions/setup-python@")
    assert "python-version: '3.13.18'" in verify[setup:].split("- uses:", 1)[0]
    assert setup < verify.index("cargo clippy")
    assert "PYO3_PYTHON: python" in verify
