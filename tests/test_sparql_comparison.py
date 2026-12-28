"""SPARQL functions, operators, casts and aggregates give the answers of RDFLib alone.

A new difference fails, and so does a known one that has gone or changed. Correct the
engine, or add the answer to tests/sparql-differences.json with its reason.
"""

import importlib.util
import sys
from pathlib import Path

from rdflib_turbo import Graph

ROOT = Path(__file__).resolve().parents[1]


def load_harness():
    path = ROOT / "scripts" / "sparql_comparison.py"
    spec = importlib.util.spec_from_file_location("sparql_comparison", path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    # Dataclass annotations resolve through sys.modules.
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


harness = load_harness()


def test_only_the_known_answers_differ_from_rdflib():
    reference = harness.load(harness.REFERENCE)
    answers = harness.run(Graph())
    assert {name: set(row) for name, row in answers.items()} == {
        name: set(row) for name, row in reference.items()
    }
    found, known = harness.differences(answers, reference), harness.known_differences()
    assert harness.differences(found, known) == {}, "new or changed differences"
    assert harness.differences(known, found) == {}, "listed differences that are gone"


def test_every_known_difference_has_a_reason():
    for group in harness.load(harness.DIFFERENCES):
        assert group["reason"].strip()
        assert group["answers"]
