"""Target-wide uniqueness executes against the borrowed native owner."""

import pyshacl_turbo as turbo
import pytest
from rdflib import Graph as ReferenceGraph
from rdflib import Literal, URIRef
from rdflib.namespace import RDF, SH
from rdflib_turbo import Graph, Store, StoreDataset

SHAPES = """@prefix sh: <http://www.w3.org/ns/shacl#>.
<urn:S> a sh:NodeShape; sh:targetClass <urn:C>; sh:uniqueValuesFor <urn:id>.
"""
DATA = "<urn:a> a <urn:C>; <urn:id> 'dup'. <urn:b> a <urn:C>; <urn:id> 'dup'."
COMPONENT = URIRef(str(SH) + "UniqueValuesForConstraintComponent")


def shapes():
    return ReferenceGraph().parse(data=SHAPES, format="turtle")


def no_serialization(*args, **kwargs):
    pytest.fail("uniqueness must borrow the native source")


@pytest.mark.parametrize("dataset", (False, True))
@pytest.mark.parametrize("filtered", (False, True))
def test_unique_values_preserves_target_domain_and_report_terms(monkeypatch, dataset, filtered):
    source = StoreDataset() if dataset else Graph(identifier=URIRef("urn:selected"))
    graph = source.default_graph if dataset else source
    graph.parse(data=DATA, format="turtle")
    monkeypatch.setattr(source, "serialize", no_serialization)
    options = {"focus_nodes": ["urn:a"]} if filtered else {}
    conforms, report, _ = turbo.validate(source, shacl_graph=shapes(), **options)
    assert not conforms
    rows = list(report.subjects(RDF.type, SH.ValidationResult))
    assert len(rows) == (1 if filtered else 2)
    for row in rows:
        assert report.value(row, SH.sourceShape) == URIRef("urn:S")
        assert report.value(row, SH.sourceConstraintComponent) == COMPONENT
        assert report.value(row, SH.value) is None
    assert len(graph) == 4


def test_unique_values_preserves_graph_scope_and_dataset_union(monkeypatch):
    source = StoreDataset(default_union=False)
    selected = source.graph(URIRef("urn:selected"))
    unrelated = source.graph(URIRef("urn:other"))
    selected.parse(data="<urn:a> a <urn:C>; <urn:id> 'dup'.", format="turtle")
    unrelated.parse(data="<urn:b> a <urn:C>; <urn:id> 'dup'.", format="turtle")
    monkeypatch.setattr(selected, "serialize", no_serialization)
    monkeypatch.setattr(source, "serialize", no_serialization)
    assert turbo.validate(selected, shacl_graph=shapes())[0]
    assert not turbo.validate(source, shacl_graph=shapes())[0]


def test_unique_values_uses_complete_sets_and_does_not_cache_across_calls():
    source = Graph().parse(data=DATA, format="turtle")
    assert not turbo.validate(source, shacl_graph=shapes())[0]
    extra = (URIRef("urn:b"), URIRef("urn:id"), Literal("additional"))
    source.add(extra)
    assert turbo.validate(source, shacl_graph=shapes())[0]
    source.remove(extra)
    assert not turbo.validate(source, shacl_graph=shapes())[0]


def test_unique_values_reads_committed_and_pending_store_without_mutation():
    from rdflib_turbo._native import SharedShapes
    from rdflib_turbo._native import shacl as native_shacl

    program = SharedShapes(
        SHAPES,
        False,
        [],
        _policy=native_shacl._REGEX_POLICY,
        _comparison_policy=native_shacl._VALUE_COMPARISON_POLICY,
    )
    with Store() as store:
        with store.transaction() as pending:
            pending.parse(data=DATA)
            assert not program.validate_transaction(pending._native, "{}", False)[0]
            assert len(pending) == 4
            assert len(store) == 0
        assert not program.validate_store(store._native, "{}", False)[0]
        assert len(store) == 4
