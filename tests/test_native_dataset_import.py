"""``Dataset.from_rdflib`` accepts native inputs by copying them (ADR 0061)."""

import os
import subprocess
import sys

import pytest
from rdflib import BNode, Literal, Namespace, URIRef
from rdflib.graph import DATASET_DEFAULT_GRAPH_ID
from rdflib.namespace import XSD
from rdflib_turbo import Dataset, Graph, Store

EX = Namespace("urn:native-import:")
EXACT = (BNode("subject"), EX.p, Literal("01", datatype=XSD.integer, normalize=False))


@pytest.mark.parametrize("identifier", [None, EX.source, BNode("source")])
def test_native_graph_input_fills_an_independent_default_graph(identifier):
    source = Graph() if identifier is None else Graph(Store(), identifier, base="urn:base")
    source.add(EXACT)
    Graph(source.store, EX.outside).add((EX.outside, EX.p, EX.o))
    source.bind("example", EX)
    imported = Dataset.from_rdflib(source)
    assert type(imported) is Dataset
    assert imported.store.backend is not source.store.backend
    assert set(imported.quads()) == {(*EXACT, DATASET_DEFAULT_GRAPH_ID)}
    assert [g.identifier for g in imported.graphs()] == [DATASET_DEFAULT_GRAPH_ID]
    assert imported.default_graph.base == source.base
    assert imported.default_union is False
    assert dict(imported.namespaces()) == dict(source.namespaces())
    imported.bind("independent", EX.other)
    assert "independent" not in dict(source.namespaces())
    source.remove(EXACT)
    source.store.backend.close()
    assert list(imported.default_graph) == [EXACT]


@pytest.mark.parametrize("union", [False, True])
def test_native_dataset_input_keeps_contexts_empty_graphs_and_settings(union):
    source = Dataset(default_union=union, default_graph_base="urn:base")
    source.default_graph.add(EXACT)
    source.graph(BNode("named")).add((EX.s, EX.p, EX.o))
    source.graph(EX.empty)
    source.bind("example", EX)
    imported = Dataset.from_rdflib(source)
    assert set(imported.quads()) == set(source.quads())
    assert {g.identifier for g in imported.graphs()} == {g.identifier for g in source.graphs()}
    assert imported.default_union is union
    assert imported.default_graph.base == "urn:base"
    assert dict(imported.namespaces()) == dict(source.namespaces())
    imported.default_graph.add((EX.new, EX.p, EX.o))
    assert (EX.new, EX.p, EX.o) not in source.default_graph


def test_native_input_reads_pending_writes_and_checks_the_requested_profile():
    source = Graph()
    with source.transaction() as pending:
        pending.add(EXACT)
        imported = Dataset.from_rdflib(pending, conformance="current")
        assert len(source) == 0
    assert list(imported.default_graph) == [EXACT]
    with pytest.raises(NotImplementedError):
        Dataset.from_rdflib(source, conformance="rdf=1.1")


def test_closed_native_input_fails():
    source = Graph()
    source.store.backend.close()
    with pytest.raises(RuntimeError, match="closed"):
        Dataset.from_rdflib(source)


def test_the_import_alias_graph_is_accepted():
    code = (
        "import rdflib_turbo_alias; rdflib_turbo_alias.install()\n"
        "import rdflib, rdflib_turbo\n"
        "g = rdflib.Graph()\n"
        "g.add((rdflib.URIRef('urn:s'), rdflib.URIRef('urn:p'), rdflib.Literal('o')))\n"
        "assert type(g) is rdflib_turbo.Graph\n"
        "assert set(rdflib_turbo.Dataset.from_rdflib(g).default_graph) == set(g)\n"
    )
    switches = {"RDFLIB_TURBO_ALIAS", "TURBO_ALIAS"}
    env = {key: value for key, value in os.environ.items() if key not in switches}
    completed = subprocess.run(
        [sys.executable, "-c", code], env=env, capture_output=True, text=True, check=False
    )
    assert completed.returncode == 0, completed.stderr


def test_parsed_literals_keep_their_lexical_form():
    lexical = "2020-04-22T17:56:44Z"
    data = f'<urn:s> <urn:p> "{lexical}"^^<{XSD.dateTime}> .'
    native = Graph().parse(data=data, format="turtle")
    assert str(native.value(URIRef("urn:s"), URIRef("urn:p"))) == lexical
