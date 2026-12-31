"""The graph of a CONSTRUCT or DESCRIBE has exactly the terms of the data, as in RDFLib."""

import copy
import pickle

import pytest
import rdflib
import rdflib_turbo
from rdflib import RDF, BNode, Literal, URIRef
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Graph, StoreDataset

S, P = URIRef("urn:s"), URIRef("urn:p")
TERMS = (
    BNode("b1"),
    BNode("a b"),
    URIRef("a"),
    URIRef(""),
    URIRef("urn:a b"),
    URIRef("http://h.example/{x}"),
    Literal("x", datatype=RDF.langString),
    Literal("x", datatype=URIRef("dt")),
    Literal("x", lang="EN"),
    Literal("01", datatype=rdflib.XSD.integer, normalize=False),
    Literal("line\n<a> \\ é"),
)
QUERIES = (
    "CONSTRUCT WHERE { ?s ?p ?o }",
    "CONSTRUCT { <x> <y> ?o } WHERE { ?s ?p ?o }",
    "DESCRIBE <urn:s>",
    "DESCRIBE <a>",
    "DESCRIBE ?s WHERE { ?s ?p ?o }",
)


def fill(graph):
    for term in TERMS:
        graph.add((S, P, term))
    graph.add((URIRef("a"), URIRef("b"), URIRef("c")))
    graph.add((BNode("b1"), URIRef("b"), BNode("a b")))
    return graph


def spelled(graph):
    return sorted(
        tuple(
            (type(term).__name__, str(term), str(getattr(term, "datatype", "")),
             str(getattr(term, "language", "")))
            for term in row
        )
        for row in graph
    )  # fmt: skip


@pytest.mark.parametrize("query", QUERIES)
@pytest.mark.parametrize("prepared", [False, True])
def test_the_result_has_the_terms_of_the_data(query, prepared):
    asked = prepareQuery(query) if prepared else query
    expected = spelled(fill(rdflib.Graph()).query(asked).graph)
    assert expected
    graph = fill(Graph())
    result = graph.query(asked).graph
    assert type(result) is Graph
    assert spelled(result) == expected
    with graph.transaction() as transaction:
        assert spelled(transaction.query(asked).graph) == expected
    dataset = StoreDataset()
    fill(dataset.default_graph)
    assert spelled(dataset.query(asked).graph) == expected


def test_a_blank_node_of_the_result_can_be_looked_up_in_the_data():
    graph = Graph().parse(data="<urn:s> <urn:p> [ <urn:q> 1 ] .")
    [node] = graph.query("CONSTRUCT WHERE { ?s <urn:p> ?o }").graph.objects()
    assert graph.value(node, URIRef("urn:q")) == Literal(1)
    size = len(graph)
    graph += graph.query("CONSTRUCT WHERE { ?s ?p ?o }").graph
    assert len(graph) == size


def test_each_row_has_its_own_blank_node_of_the_template():
    query = "CONSTRUCT { [] <urn:is> ?o } WHERE { ?s ?p ?o }"
    result = fill(Graph()).query(query).graph
    assert len(set(result.subjects())) == len(result) == len(TERMS) + 2
    again = fill(Graph()).query(query).graph
    assert not set(result.subjects()) & set(again.subjects())


def test_the_result_is_a_graph_of_its_own():
    graph = fill(Graph(conformance="current"))
    result = graph.query("CONSTRUCT WHERE { ?s ?p ?o }")
    size = len(graph)
    result.graph.remove((None, None, None))
    result.graph.add((S, P, Literal("new")))
    assert len(result.graph) == 1 and len(graph) == size
    assert result.graph.conformance.canonical == graph.conformance.canonical
    graph.remove((None, None, None))
    assert len(result.graph) == 1


@pytest.mark.parametrize("query", QUERIES[1:3])
def test_the_result_has_the_prefixes_that_rdflib_gives_it(query):
    """Those of a new graph, and for DESCRIBE also those of the graph that was asked."""
    found = []
    for kind in (rdflib.Graph, Graph):
        graph = fill(kind())
        graph.bind("mine", "urn:mine#")
        graph.bind("foaf", "urn:other#")
        found.append(set(graph.query(query).graph.namespaces()))
    assert found[1] == found[0]
    assert (("mine", URIRef("urn:mine#")) in found[0]) is query.startswith("DESCRIBE")


@pytest.mark.parametrize("query", QUERIES)
@pytest.mark.parametrize("again", [lambda value: pickle.loads(pickle.dumps(value)), copy.deepcopy])
def test_the_graph_of_a_result_can_be_pickled_and_copied(query, again):
    # A result itself cannot, as in RDFLib.
    result = fill(Graph(conformance="current")).query(query).graph
    expected = spelled(result)
    assert expected
    graph = again(result)
    assert type(graph) is Graph
    assert spelled(graph) == expected
    assert graph.identifier == result.identifier
    assert set(graph.namespaces()) == set(result.namespaces())
    assert graph.conformance.canonical == result.conformance.canonical
    graph.remove((None, None, None))
    assert spelled(result) == expected


def test_a_result_is_used_as_rdflib_uses_it():
    query = "CONSTRUCT WHERE { <urn:s> <urn:p> ?o }"
    results = []
    for kind in (rdflib.Graph, Graph):
        graph = kind().parse(data='<urn:s> <urn:p> "x"@EN, 1 .')
        result = graph.query(query)
        assert spelled(result) == spelled(result.graph) == spelled(graph)
        assert len(result) == 2 and bool(result)
        results.append(result)
    for name in ("turtle", "nt", "xml"):
        texts = [sorted(result.serialize(format=name).splitlines()) for result in results]
        assert texts[1] == texts[0]
    empty = Graph().query(query)
    assert list(empty) == [] and len(empty) == 0


def test_a_named_graph_and_the_terms_of_rdf_1_2_survive():
    dataset = StoreDataset()
    text = """<urn:g> { <urn:s> <urn:p> "a"@EN--rtl, <<( _:b <urn:q> "é"@fr-BE )>>, _:b, 01 }"""
    dataset.parse(data=text, format="trig")
    named = dataset.graph(URIRef("urn:g"))
    terms = {rdflib_turbo.DirectionalLiteral, rdflib_turbo.TripleTerm, BNode, Literal}
    assert {type(term) for term in named.objects()} == terms
    query = "CONSTRUCT { ?s ?p ?o } WHERE { GRAPH <urn:g> { ?s ?p ?o } }"
    for result in (dataset.query(query), named.query("CONSTRUCT WHERE { ?s ?p ?o }")):
        assert {repr(row) for row in result.graph} == {repr(row) for row in named}


def test_the_result_of_a_store_has_the_terms_of_the_data():
    query = "CONSTRUCT WHERE { ?s ?p ?o }"
    graph = fill(Graph())
    expected = spelled(fill(rdflib.Graph()).query(query).graph)
    result = graph.store.backend.query(query).graph
    assert type(result) is rdflib.Graph
    assert spelled(result) == expected
