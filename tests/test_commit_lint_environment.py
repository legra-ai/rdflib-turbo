"""The commit hook lints Python without building the native project, and checks the source list."""

import json
import os
import shutil
import subprocess
import sys
import tomllib
from hashlib import sha256
from pathlib import Path

import pytest

LISTED = "src/modules.rs"


@pytest.fixture
def project(tmp_path):
    """A small project that the hook accepts, with the environment to run it in."""
    root = Path(__file__).resolve().parents[1]
    ruff_settings = tomllib.loads((root / "pyproject.toml").read_text())["tool"]["ruff"]
    lock = tomllib.loads((root / "uv.lock").read_text())
    ruff = next(package["version"] for package in lock["package"] if package["name"] == "ruff")
    (tmp_path / "pyproject.toml").write_text(
        '[build-system]\nrequires = []\nbuild-backend = "blocked_backend"\n'
        'backend-path = ["."]\n\n[project]\nname = "lint-build-sentinel"\n'
        'version = "0.1.0"\nrequires-python = ">=3.11"\n\n'
        f'[project.optional-dependencies]\ntest = ["ruff=={ruff}"]\n\n'
        f'[dependency-groups]\ndev = ["ruff=={ruff}"]\n\n'
        f"[tool.ruff]\nline-length = {ruff_settings['line-length']}\n"
    )
    (tmp_path / "blocked_backend.py").write_text(
        'raise RuntimeError("Lint invoked the native project build backend")\n'
    )
    for directory in ("python", "tests", "scripts", "bin", "src"):
        (tmp_path / directory).mkdir()
    (tmp_path / "python/probe.py").write_text("value = 1\n")
    cargo = tmp_path / "bin/cargo"
    cargo.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> cargo-invocations\n')
    cargo.chmod(0o755)
    formatter = tmp_path / "scripts/fmt.sh"
    formatter.write_text("#!/bin/sh\nexit 0\n")
    formatter.chmod(0o755)
    checker = "scripts/check_coverage_sources.py"
    shutil.copyfile(root / checker, tmp_path / checker)
    (tmp_path / LISTED).write_bytes(b"mod probe;\n")
    (tmp_path / "native-coverage-sources.json").write_text(
        json.dumps({LISTED: {"sha256": sha256(b"mod probe;\n").hexdigest()}})
    )
    hook = tmp_path / "pre-commit"
    hook.write_bytes((root / ".githooks/pre-commit").read_bytes())
    shutil.copytree(
        root / "tools/dev",
        tmp_path / "tools/dev",
        ignore=shutil.ignore_patterns(".venv", "__pycache__"),
    )
    # A hook that runs these tests sets variables such as GIT_INDEX_FILE for its own repository.
    environment = {name: text for name, text in os.environ.items() if not name.startswith("GIT_")}
    for name in ("VIRTUAL_ENV", "UV_PROJECT", "UV_PROJECT_ENVIRONMENT", "UV_NO_SYNC"):
        environment.pop(name, None)
    environment["PATH"] = str(tmp_path / "bin") + os.pathsep + environment["PATH"]
    environment["UV_PYTHON"] = sys.executable

    def run(*command):
        return subprocess.run(
            command, cwd=tmp_path, env=environment, capture_output=True, text=True, check=False
        )

    for command in (["uv", "lock"], ["git", "init", "-q"], ["git", "add", "."]):
        prepared = run(*command)
        assert prepared.returncode == 0, prepared.stdout + prepared.stderr
    return tmp_path, run


def test_commit_lint_runs_when_project_build_backend_is_unavailable(project):
    folder, run = project
    result = run("sh", "pre-commit")
    assert result.returncode == 0, result.stdout + result.stderr
    assert (folder / "cargo-invocations").read_text().splitlines() == [
        "clippy --workspace --lib --tests --locked -- -D warnings"
    ]


def test_commit_fails_early_when_the_hash_of_a_listed_source_is_wrong(project):
    folder, run = project
    (folder / LISTED).write_bytes(b"mod probe;\nmod other;\n")
    assert run("git", "add", LISTED).returncode == 0
    result = run("sh", "pre-commit")
    assert result.returncode == 1
    assert sha256(b"mod probe;\nmod other;\n").hexdigest() in result.stderr
    assert not (folder / "cargo-invocations").exists()


def test_commit_fails_when_the_check_of_the_source_list_is_gone(project):
    folder, run = project
    (folder / "scripts/check_coverage_sources.py").unlink()
    assert run("sh", "pre-commit").returncode == 1
    assert not (folder / "cargo-invocations").exists()
