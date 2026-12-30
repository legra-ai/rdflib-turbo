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
    "copy": (Dataset, lambda dataset: dataset.copy()),
    "pickle": (Dataset, lambda dataset: pickle.loads(pickle.dumps(dataset))),
    "deepcopy": (Dataset, copy.deepcopy),
    "from native": (Dataset, Dataset.from_rdflib),
    "from RDFLib": (ReferenceDataset, Dataset.from_rdflib),
    "to RDFLib": (Dataset, lambda dataset: dataset.to_rdflib()),
    "there and back": (ReferenceDataset, lambda d: Dataset.from_rdflib(d).to_rdflib()),
}


@pytest.mark.parametrize("formula", [False, True])
@pytest.mark.parametrize("name", [EX.mine, BNode("mine")])
@pytest.mark.parametrize("way", WAYS)
def test_the_default_graph_that_a_program_chose_stays(way, name, formula):
    """`Dataset.from_rdflib` lost the statements of the unnamed graph. RDFLib's own pickle
    keeps all statements, but makes the unnamed graph the default again."""
    kind, take = WAYS[way]
    if formula and kind is ReferenceDataset:
        pytest.skip("from_rdflib refuses RDFLib's formulas")
    source = kind(default_graph_base="http://b/")
    source.add((EX.unnamed, EX.p, EX.o))
    source.graph(EX.other).add((EX.other, EX.p, EX.o))
    source.graph(EX.empty)
    if formula:
        source.graph(EX.n3).parse(data="{ <urn:a> <urn:b> <urn:c> } <urn:p> <urn:o> .", format="n3")
    source.default_graph = source.graph(name, base="http://mine/")
    source.add((EX.mine, EX.p, EX.o))
    result = take(source)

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
