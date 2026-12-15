"""Artifact policy helpers must import without Unix measurement facilities."""

import subprocess
import sys
from pathlib import Path


def test_helpers_import_without_resource_and_unsupported_measurements_fail():
    scripts = Path(__file__).resolve().parents[1] / "scripts"
    code = """
import builtins
import sys
sys.path.insert(0, sys.argv[1])
original = builtins.__import__
def without_resource(name, *args, **kwargs):
    if name == "resource":
        raise ModuleNotFoundError("resource is unavailable")
    return original(name, *args, **kwargs)
builtins.__import__ = without_resource
import foundation_published_worker
import foundation_published
import foundation_upgrade
import foundation_upgrade_runtime
import shacl_comparison_worker
sys.platform = "win32"
try:
    shacl_comparison_worker.peak_rss_bytes()
except RuntimeError as error:
    assert "Unsupported peak RSS units on win32" in str(error)
else:
    raise AssertionError("Unsupported measurement must fail explicitly")
"""
    result = subprocess.run(
        [sys.executable, "-I", "-B", "-c", code, str(scripts)],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
