"""Windows can import the controller without Unix-only diagnostic modules."""

import subprocess
import sys
import unittest
from pathlib import Path


class HostImportTests(unittest.TestCase):
    def test_missing_unix_apis_do_not_prevent_import_or_host_refusal(self):
        scripts = Path(__file__).resolve().parents[1] / "scripts"
        code = f"""
import builtins
import os
import sys
from unittest.mock import patch
original_import = builtins.__import__
def windows_import(name, *args, **kwargs):
    if name == 'resource':
        raise ModuleNotFoundError('resource is unavailable on Windows')
    return original_import(name, *args, **kwargs)
builtins.__import__ = windows_import
for name in ('getloadavg', 'sched_getaffinity'):
    if hasattr(os, name):
        delattr(os, name)
sys.path.insert(0, {str(scripts)!r})
import foundation_cohort_host as host
import foundation_cohort
with patch.object(host.platform, 'system', return_value='Windows'):
    try:
        host.snapshot()
    except ValueError as error:
        assert 'Windows' in str(error)
    else:
        raise AssertionError('unsupported collector host was admitted')
"""
        result = subprocess.run(
            [sys.executable, "-I", "-B", "-c", code], capture_output=True, text=True, check=False
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
