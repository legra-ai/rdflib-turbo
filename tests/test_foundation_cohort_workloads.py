"""Adapters retain worker evidence and require exact original native identity."""

import copy
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_workloads import matched_record, nt, nt_record


class FoundationWorkloadTests(unittest.TestCase):
    def test_both_modern_sdk_arms_use_the_native_serializer_contract(self):
        measurement = Mock()
        measurement.invoke.side_effect = lambda *args: {
            "records": [
                {
                    "scope": "default",
                    "encoding": "str",
                    "base_rows": 99997,
                    "total_expected_rows": 100000,
                    "rdflib_version": "7.6.0",
                    "pyoxigraph_loaded": False,
                    "product_native_modules": ["/runtime/native.so"],
                    "correctness": {"count": 100000},
                    "fixture_document_sha256": "a" * 64,
                    "serialize_cpu_ns": 10,
                    "serialize_wall_ns": 20,
                    "process_peak_after_serialize_before_audit_bytes": 30,
                }
            ]
        }
        projects = {"nt": {arm: {"project": f"/runtime/{arm}"} for arm in ("base", "head")}}
        nt(measurement, projects)
        self.assertEqual(measurement.invoke.call_count, 10)
        for call in measurement.invoke.call_args_list:
            arguments = call.args[0]
            self.assertEqual(arguments[arguments.index("--arm") + 1], "candidate")

    def test_matched_requires_equal_complete_gate_and_native_hash(self):
        value = {
            "gate": {"status": "equal"},
            "authority": {"native_sha256": {"/runtime/native.so": "a" * 64}},
            "stages": {"total": {"cpu_ns": 10, "wall_ns": 20}},
            "peak_rss_bytes": 30,
        }
        self.assertEqual(matched_record(value, "a" * 64)["peak_bytes"], 30)
        for field, replacement in [
            ("gate", {"status": "different"}),
            ("authority", {"native_sha256": {}}),
        ]:
            altered = copy.deepcopy(value)
            altered[field] = replacement
            with self.assertRaises(ValueError):
                matched_record(altered, "a" * 64)
        with self.assertRaises(ValueError):
            matched_record(value, "b" * 64)

    def test_nt_requires_full_fixed_workload_and_unchanged_witness(self):
        value = {
            "arm": "prior",
            "scope": "default",
            "encoding": "str",
            "base_rows": 99997,
            "total_expected_rows": 100000,
            "rdflib_version": "7.6.0",
            "pyoxigraph_loaded": False,
            "product_native_modules": ["/runtime/native.so"],
            "correctness": {"count": 100000},
            "fixture_document_sha256": "a" * 64,
            "serialize_cpu_ns": 10,
            "serialize_wall_ns": 20,
            "process_peak_after_serialize_before_audit_bytes": 30,
        }
        record, witness = nt_record(value, None)
        self.assertTrue(record["oracle"])
        nt_record(value, witness)
        for field, replacement in [
            ("total_expected_rows", 1000),
            ("pyoxigraph_loaded", True),
            ("correctness", {"count": 99999}),
            ("fixture_document_sha256", "b" * 64),
        ]:
            altered = copy.deepcopy(value)
            altered[field] = replacement
            with self.assertRaises(ValueError):
                nt_record(altered, witness)


if __name__ == "__main__":
    unittest.main()
