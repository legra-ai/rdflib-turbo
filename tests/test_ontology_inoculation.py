"""Ontology inoculation is a private staged copy on the borrowed native owner."""

import json

import pytest
from rdflib import Namespace, URIRef
from rdflib_turbo import Graph, Store, StoreDataset
from rdflib_turbo._inoculation import OntologyInoculation, _native_ontology
from rdflib_turbo._native import SharedShapes
from rdflib_turbo._native import shacl as _native_shacl

EX = Namespace("urn:ex:")
RDFS_SUBCLASS = URIRef("http://www.w3.org/2000/01/rdf-schema#subClassOf")
ONTOLOGY = f"<{EX.Child}> <{RDFS_SUBCLASS}> <{EX.Parent}> .\n"
AXIOM = (EX.Child, RDFS_SUBCLASS, EX.Parent)
DATA = f"<{EX.x}> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <{EX.Child}> .\n"
SHAPES = """@prefix sh: <http://www.w3.org/ns/shacl#>.
<urn:ex:S> sh:targetClass <urn:ex:Parent>; sh:property [sh:path <urn:ex:name>; sh:minCount 1].
"""
INOCULATION = URIRef("urn:pyshacl:inoculation")


def program():
    return SharedShapes(
        SHAPES,
        False,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )


def ontology():
    return OntologyInoculation(ONTOLOGY, [("ex", str(EX)), ("rdf", "urn:not-rdf#")])


def settings(inference):
    return "{}" if inference is None else json.dumps({"inference": inference})


@pytest.mark.parametrize("inference", [None, "rdfs"])
@pytest.mark.parametrize("inplace", [False, True])
def test_graph_inoculation_feeds_inference_and_is_published_only_in_place(inference, inplace):
    graph = Graph()
    graph.parse(data=DATA, format="nt")
    with graph._validate_shared_shapes(
        program(), settings(inference), inplace, ontology()
    ) as result:
        # SHACL class targets follow the inoculated rdfs:subClassOf axiom.
        assert result[0] is False
    assert (AXIOM in graph) is inplace
    assert (dict(graph.namespaces()).get("ex") == URIRef(EX)) is inplace


@pytest.mark.parametrize("inplace", [False, True])
def test_graph_transaction_inoculation_stays_in_the_pending_scope(inplace):
    graph = Graph()
    graph.parse(data=DATA, format="nt")
    with graph.transaction() as pending:
        with pending._validate_shared_shapes(
            program(), settings("rdfs"), inplace, ontology()
        ) as result:
            assert not result[0]
        assert (AXIOM in pending) is inplace
    assert (AXIOM in graph) is inplace


@pytest.mark.parametrize("inplace", [False, True])
def test_dataset_inoculation_uses_the_reserved_named_graph(inplace):
    dataset = StoreDataset()
    dataset.default_graph.parse(data=DATA, format="nt")
    with dataset._validate_shared_shapes(
        program(), settings("rdfs"), inplace, ontology()
    ) as result:
        assert not result[0]
    assert (AXIOM in dataset.graph(INOCULATION)) is inplace
    assert AXIOM not in dataset.default_graph


@pytest.mark.parametrize("inplace", [False, True])
def test_store_inoculation_is_private_unless_in_place(inplace):
    with Store() as store:
        store.parse(data=DATA, format="nt")
        before = len(store)
        with store._validate_shared_shapes(
            program(), settings("rdfs"), inplace, ontology()
        ) as result:
            assert not result[0]
        assert (len(store) > before) is inplace


def test_existing_prefixes_are_kept_and_report_text_sees_ontology_prefixes():
    graph = Graph(bind_namespaces="none")
    graph.parse(data=DATA, format="nt")
    graph.bind("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#")
    with graph._validate_shared_shapes(program(), settings("rdfs"), True, ontology()) as result:
        assert "ex:x" in result[2]
    namespaces = dict(graph.namespaces())
    assert namespaces["rdf"] == URIRef("http://www.w3.org/1999/02/22-rdf-syntax-ns#")
    assert namespaces["ex"] == URIRef(EX)


def test_inoculation_rejects_untyped_requests():
    with pytest.raises(TypeError, match="N-Triples string"):
        OntologyInoculation(b"<urn:a> <urn:b> <urn:c> .")
    with pytest.raises(TypeError, match="OntologyInoculation"):
        _native_ontology(ONTOLOGY)
    with pytest.raises(ValueError):
        OntologyInoculation("not n-triples")
    assert _native_ontology(None) is None


def test_a_failed_inoculated_transaction_validation_rolls_back():
    graph = Graph()
    graph.parse(data=DATA, format="nt")
    with pytest.raises(RuntimeError, match="stop"):
        with graph.transaction() as pending:
            with pending._validate_shared_shapes(program(), settings("rdfs"), True, ontology()):
                raise RuntimeError("stop")
    assert AXIOM not in graph
