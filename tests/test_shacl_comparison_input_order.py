"""Fresh-process hash randomization cannot change paired parse input bytes."""

import importlib.util
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


class InputOrderTests(unittest.TestCase):
    def worker(self):
        spec = importlib.util.spec_from_file_location(
            "ordered_input_worker",
            Path(__file__).resolve().parents[1] / "scripts/shacl_comparison_worker.py",
        )
        worker = importlib.util.module_from_spec(spec)
        with patch.dict(sys.modules, {"resource": Mock()}):
            spec.loader.exec_module(worker)
        return worker

    def test_identical_graph_orders_produce_identical_transport_without_changing_terms(self):
        worker = self.worker()
        lines = [
            '<urn:z> <urn:p> "01"^^<urn:integer> .',
            '<urn:a> <urn:p> "literal\u0085and\u2028separator\\ntext" .',
            '_:original <urn:p> "value"@en .',
        ]
        first = Mock()
        first.serialize.return_value = "\n".join(lines) + "\n"
        second = Mock()
        second.serialize.return_value = "\n".join(reversed(lines)) + "\n"
        a, b = worker.ordered_nt_input(first), worker.ordered_nt_input(second)
        self.assertEqual(a, b)
        self.assertCountEqual(a.split("\n")[:-1], lines)
        first.serialize.assert_called_once_with(format="nt")

    def test_sample_requires_exact_oracle_input_bytes(self):
        worker = self.worker()
        text = '<urn:s> <urn:p> "01"^^<urn:integer> .\n'
        expected = {"input_sha256": worker.sha(text.encode())}
        worker.require_input_identity(expected, text)
        with self.assertRaisesRegex(ValueError, "input"):
            worker.require_input_identity(expected, text.replace('"01"', '"1"'))


if __name__ == "__main__":
    unittest.main()
