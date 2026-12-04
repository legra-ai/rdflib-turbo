"""Local native-uv environments must never become source-distribution inputs."""

import tomllib
from fnmatch import fnmatchcase
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]


@pytest.mark.parametrize(
    "path",
    [
        "tools/docs/.venv/bin/python",
        "tools/dev/.venv/bin/ruff",
        "tools/docs/.venv/lib/python3.15/site-packages/numpy/native.so",
    ],
)
def test_sdist_excludes_local_tool_environments(path):
    config = tomllib.loads((ROOT / "pyproject.toml").read_text())["tool"]["maturin"]
    assert any(fnmatchcase(path, entry["path"]) for entry in config["include"])
    assert any(fnmatchcase(path, pattern) for pattern in config["exclude"]), (
        f"The explicit tools include would package this installed environment: {path}"
    )
