"""Explicit native copies own their selected scope without Python RDF transport."""

import copy
import pickle

import pytest
from rdflib import BNode, Literal, Namespace, URIRef
from rdflib import Dataset as ReferenceDataset
from rdflib import Graph as ReferenceGraph
from rdflib.namespace import RDF, XSD
from rdflib_turbo import Dataset, Graph, Store, StoreDataset

EX = Namespace("urn:native-copy:")


def forbid(*args, **kwargs):
    raise AssertionError("native copy must not serialize or traverse Python triples")


@pytest.mark.parametrize("identifier", [None, EX.source, BNode("source")])
def test_graph_copy_selects_only_its_scope_and_owns_exact_terms(identifier, monkeypatch):
    source = Graph() if identifier is None else Graph(Store(), identifier)
    original = (BNode("subject"), EX.p, Literal("01", datatype=XSD.integer, normalize=False))
    source.add(original)
    outside = Graph(source.store, EX.outside)
    outside.add((EX.outside, RDF.type, EX.Outside))
    source.bind("example", EX)
    monkeypatch.setattr(Graph, "__iter__", forbid)
    monkeypatch.setattr(ReferenceGraph, "serialize", forbid)
    monkeypatch.setattr(Dataset, "from_rdflib", forbid)
    copied = source.copy()
    assert copied.identifier == source.identifier
    assert copied.store.backend is not source.store.backend
    assert copied.last_inference is None
    assert len(copied) == 1 and original in copied
    assert len(Graph(copied.store, EX.outside)) == 0
    assert dict(copied.namespaces()) == dict(source.namespaces())
    source.remove(original)
    source.store.backend.close()
    assert original in copied
    copied.add((EX.new, EX.p, EX.o))
    assert len(copied) == 2


@pytest.mark.parametrize("union", [False, True])
def test_dataset_copy_preserves_all_contexts_empty_graphs_and_namespace_ownership(
    union, monkeypatch
):
    source = StoreDataset(default_union=union)
    blank = BNode("graph")
    source.default_graph.add((EX.default, EX.p, EX.o))
    source.graph(blank).add((EX.blank, EX.p, Literal("text", lang="EN")))
    source.graph(EX.empty)
    source.bind("example", EX)
    monkeypatch.setattr(Graph, "__iter__", forbid)
    monkeypatch.setattr(ReferenceGraph, "serialize", forbid)
    copied = source.copy()
    assert copied.default_union is union
    assert copied.last_inference is None
    assert set(copied.quads()) == set(source.quads())
    assert {g.identifier for g in copied.graphs()} == {g.identifier for g in source.graphs()}
    assert dict(copied.namespaces()) == dict(source.namespaces())
    copied.bind("independent", EX.other)
    assert dict(copied.namespaces()) != dict(source.namespaces())
    source.store.backend.close()
    assert len(copied.graph(blank)) == 1


@pytest.mark.parametrize("dataset", [False, True])
def test_copy_reads_pending_transaction_view_without_publishing_to_source(dataset):
    original = StoreDataset() if dataset else Graph()
    if dataset:
        original.graph(EX.pending)
    failure = ValueError("rollback")
    with pytest.raises(ValueError) as caught:
        with original.transaction() as transaction:
            target = transaction.graph(EX.pending) if dataset else transaction
            target.add((EX.pending, EX.p, EX.o))
            transaction.bind("pending", EX)
            copied = transaction.copy()
            copied_target = copied.graph(EX.pending) if dataset else copied
            assert (EX.pending, EX.p, EX.o) in copied_target
            assert dict(copied.namespaces())["pending"] == URIRef(EX)
            assert len(original.graph(EX.pending) if dataset else original) == 0
            raise failure
    assert caught.value is failure
    assert len(original.graph(EX.pending) if dataset else original) == 0
    assert (EX.pending, EX.p, EX.o) in copied_target
    assert "pending" not in dict(original.namespaces())


def test_copy_of_closed_source_fails():
    graph = Graph()
    graph.store.backend.close()
    with pytest.raises(RuntimeError, match="closed"):
        graph.copy()


def test_persistent_pending_copy_survives_source_rollback_and_database_reopen(tmp_path):
    path = tmp_path / "source"
    pending = BNode("pending")
    statement = (BNode("subject"), EX.p, Literal("01", datatype=XSD.integer, normalize=False))
    with Store(path) as store:
        Graph(store, EX.committed).add((EX.before, EX.p, EX.o))
        with pytest.raises(ValueError, match="rollback"):
            with store.transaction() as transaction:
                source = StoreDataset(transaction)
                source.graph(pending).add(statement)
                source.graph(EX.empty_pending)
                copied = source.copy()
                assert statement in copied.graph(pending)
                raise ValueError("rollback")
    with Store(path) as reopened:
        assert len(Graph(reopened, EX.committed)) == 1
        assert len(Graph(reopened, pending)) == 0
        assert not reopened._native.contains_named_graph(("uri", str(EX.empty_pending), None, None))
    assert statement in copied.graph(pending)
    assert EX.empty_pending in {context.identifier for context in copied.graphs()}
    copied.graph(pending).add((EX.after, EX.p, EX.o))
    assert len(copied.graph(pending)) == 2


WAYS = {
    "copy": lambda dataset: dataset.copy(),
    "pickle": lambda dataset: pickle.loads(pickle.dumps(dataset)),
    "deepcopy": copy.deepcopy,
}


@pytest.mark.parametrize("formula", [False, True])
@pytest.mark.parametrize("name", [EX.mine, BNode("mine")])
@pytest.mark.parametrize("way", WAYS)
def test_the_default_graph_that_a_program_chose_stays(way, name, formula):
    """RDFLib's own pickle keeps all statements, but makes the unnamed graph the default again."""
    source = Dataset(default_graph_base="http://b/")
    source.add((EX.unnamed, EX.p, EX.o))
    source.graph(EX.other).add((EX.other, EX.p, EX.o))
    source.graph(EX.empty)
    if formula:
        source.graph(EX.n3).parse(data="{ <urn:a> <urn:b> <urn:c> } <urn:p> <urn:o> .", format="n3")
    source.default_graph = source.graph(name, base="http://mine/")
    source.add((EX.mine, EX.p, EX.o))
    result = WAYS[way](source)

    def rows(dataset):
        return {row for row in dataset.quads() if row[0] in {EX.unnamed, EX.other, EX.mine}}

    assert rows(result) == rows(source) and len(rows(result)) == 3
    assert {g.identifier for g in result.graphs()} >= {g.identifier for g in source.graphs()} - {
        g.identifier for g in source.graphs() if type(g).__name__ == "QuotedGraph"
    }
    assert result.default_graph.identifier == name
    assert result.default_graph.base == "http://mine/"
    result.add((EX.later, EX.p, EX.o))
    assert (EX.later, EX.p, EX.o) in result.graph(name)
    assert len(source.default_graph) == 1


@pytest.mark.parametrize("name", [EX.mine, BNode("mine")])
def test_queries_after_from_rdflib_read_the_default_graph_that_a_program_chose(name):
    """SPARQL reads the unnamed graph of our store, so from_rdflib moves the chosen one there."""
    source = ReferenceDataset()
    source.add((EX.unnamed, EX.p, EX.o))
    source.graph(EX.other).add((EX.other, EX.p, EX.o))
    source.default_graph = source.graph(name)
    source.add((EX.mine, EX.p, EX.o))
    result = Dataset.from_rdflib(source)
    for query in (
        "SELECT ?s { ?s ?p ?o }",
        "SELECT ?s { GRAPH ?g { ?s ?p ?o } }",
        "SELECT ?s { GRAPH <urn:x-rdflib:default> { ?s ?p ?o } }",
    ):
        assert set(result.query(query)) == set(source.query(query)) != set()
    native = Dataset.from_rdflib(result)
    assert set(native.quads()) == set(result.quads())
    native.default_graph = native.graph(EX.other)
    again = Dataset.from_rdflib(native)
    assert again.default_graph.identifier == Dataset().default_graph.identifier
    assert set(again.query("SELECT ?s { ?s ?p ?o }")) == {(EX.mine,)}
    assert set(again.quads()) == set(native.quads())


def add_formula(dataset):
    dataset.graph(EX.n3).parse(data="{ <urn:a> <urn:b> <urn:c> } <urn:p> <urn:o> .", format="n3")


def test_from_rdflib_keeps_what_queries_read_if_formulas_come_later():
    source = Dataset()
    source.add((EX.unnamed, EX.p, EX.o))
    source.graph(EX.mine).add((EX.mine, EX.p, EX.o))
    source.default_graph = source.graph(EX.mine)
    result = Dataset.from_rdflib(source)
    add_formula(result)
    query = "SELECT ?s { ?s ex:p ?o }"
    for dataset in (source, result, Dataset.from_rdflib(result)):
        assert set(dataset.query(query, initNs={"ex": EX})) == {(EX.unnamed,)}


@pytest.mark.parametrize("name", [EX.mine, BNode("mine")])
@pytest.mark.parametrize("removed", [None, "before", "after"])
def test_from_rdflib_of_a_dataset_with_formulas_keeps_the_chosen_default_graph(name, removed):
    """RDFLib evaluates queries there, and reads the chosen graph."""

    def remove_formula(dataset):
        dataset.graph(EX.n3).remove((None, URIRef("urn:p"), None))

    datasets = []
    for kind in (ReferenceDataset, Dataset):
        dataset = kind()
        dataset.add((EX.unnamed, EX.p, EX.o))
        dataset.graph(name).add((EX.mine, EX.p, EX.o))
        add_formula(dataset)
        dataset.default_graph = dataset.graph(name)
        if removed == "before":
            remove_formula(dataset)
        datasets.append(dataset)
    result = Dataset.from_rdflib(datasets[1])
    if removed == "after":
        remove_formula(result)
    assert result.default_graph.identifier == name
    for query in (
        "SELECT ?s { ?s ex:p ?o }",
        "SELECT ?s { GRAPH ?g { ?s ex:p ?o } }",
        "SELECT ?s { GRAPH <urn:x-rdflib:default> { ?s ex:p ?o } }",
    ):
        found = [set(d.query(query, initNs={"ex": EX})) for d in (*datasets, result)]
        assert found[2] == found[1] == found[0] != set()
