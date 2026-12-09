"""The parent must never create bytecode in authenticated original sources."""

import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort import require_parent_interpreter


class FoundationParentTests(unittest.TestCase):
    def test_bytecode_writing_is_rejected_before_original_inputs_are_opened(self):
        with patch("sys.dont_write_bytecode", False):
            with self.assertRaisesRegex(ValueError, "bytecode"):
                require_parent_interpreter()
        with patch("sys.dont_write_bytecode", True):
            require_parent_interpreter()


if __name__ == "__main__":
    unittest.main()
