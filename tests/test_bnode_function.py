"""BNODE("text") in SPARQL: a new node for each query and operation, the same one within it.

As in RDFLib. SPARQL 1.1 (17.4.2.9) wants the same node only within one solution.
"""

import re

import pytest
import rdflib
import rdflib_turbo as rt
from rdflib import BNode, Literal, URIRef
from rdflib.plugins.sparql import prepareQuery

S, STREET, ADDRESS = URIRef("urn:s"), URIRef("urn:street"), URIRef("urn:address")
ADDRESSES = """CONSTRUCT { ?s <urn:address> ?x . ?x <urn:street> ?o }
WHERE { ?s <urn:street> ?o BIND(BNODE(?o) AS ?x) }"""
TEXTS = ("b1", "a b", "", "é", "literal0cc175b9c0f1b6a831c399e269772661", "0", "_:b1")
NEW_NAME = re.compile("[a-f][0-9a-f]{0,31}")


def nodes(graph):
    return {term for row in graph for term in row[:3] if isinstance(term, BNode)}


@pytest.mark.parametrize("prepared", (False, True))
@pytest.mark.parametrize("make", (rdflib.Graph, rt.Graph, rt.Dataset))
def test_the_results_of_two_queries_do_not_share_nodes(make, prepared):
    query = prepareQuery(ADDRESSES) if prepared else ADDRESSES
    first, second = make(), make()
    for graph, subject in ((first, "urn:a"), (second, "urn:b")):
        graph.add((URIRef(subject), STREET, Literal("Main")))
    found = [nodes(graph.query(query).graph) for graph in (first, second, first)]
    assert [len(each) for each in found] == [1, 1, 1]
    assert len(set().union(*found)) == 3
    out = rt.Graph()
    out += first.query(query).graph
    out += second.query(query).graph
    assert (len(out), len(nodes(out))) == (4, 2)


@pytest.mark.parametrize("text", TEXTS)
def test_a_node_of_the_data_is_never_made_again(text):
    data = rt.Graph()
    data.add((BNode(text), STREET, Literal(text)))
    data += data.query(ADDRESSES).graph
    assert len(data) == 3
    assert len(nodes(data)) == 2


@pytest.mark.parametrize("text", TEXTS)
@pytest.mark.parametrize("make", (rdflib.Graph, rt.Graph, rt.Dataset, rt.Store))
def test_an_update_does_not_write_to_a_node_of_the_data(make, text):
    data = make()
    data.update("INSERT DATA { <urn:a> <urn:p> _:b1 . _:b1 <urn:old> 1 }")
    if make is not rt.Store:
        data.add((BNode(text), URIRef("urn:old"), Literal(1)))
    data.update(f'INSERT {{ ?x <urn:new> 1 }} WHERE {{ BIND(BNODE("{text}") AS ?x) }}')
    both = data.query("ASK { ?x <urn:new> ?a ; <urn:old> ?b }")
    assert not bool(both.askAnswer if make is not rt.Store else both)


# Each query gives a table whose values are compared with each other.
WITHIN = (
    'SELECT (BNODE("a") AS ?x) (BNODE("a") AS ?y) (BNODE("b") AS ?z) {}',
    'SELECT ?x ?y { VALUES ?v { 1 2 3 } BIND(BNODE("a") AS ?x) BIND(BNODE(STR(?v)) AS ?y) }',
    'SELECT ?x ?y { BIND(BNODE("a") AS ?x) { SELECT (BNODE("a") AS ?y) {} } }',
    'SELECT ?x ?y { { SELECT (BNODE("a") AS ?x) {} } UNION { BIND(BNODE("a") AS ?y) } }',
    'SELECT ?x { BIND(BNODE("a") AS ?x) FILTER EXISTS { BIND(BNODE("a") AS ?y) FILTER(?x = ?y) } }',
    'SELECT ?x { BIND(BNODE("a") AS ?x) FILTER NOT EXISTS { FILTER(?x = BNODE("a")) } }',
    'SELECT ?x ?y { BIND(BNODE("a"@en) AS ?x) BIND(BNODE("a"@EN) AS ?y) }',
    'SELECT ?x ?y { BIND(BNODE("a"@en) AS ?x) BIND(BNODE("a") AS ?y) }',
    'SELECT ?x ?y { BIND(BNODE("1") AS ?x) BIND(BNODE(1) AS ?y) }',
    'SELECT ?x ?y { BIND(BNODE("a b") AS ?x) BIND(BNODE("a b") AS ?y) }',
    'SELECT ?x ?y { BIND(BNODE("") AS ?x) BIND(BNODE("") AS ?y) }',
    "SELECT ?x ?y { VALUES ?v { 1 2 } BIND(BNODE() AS ?x) BIND(BNODE() AS ?y) }",
    'SELECT (SAMPLE(BNODE("a")) AS ?x) (SAMPLE(BNODE("a")) AS ?y) { VALUES ?v { 1 2 } }',
    'SELECT ?x (COUNT(*) AS ?y) { VALUES ?v { 1 2 } } GROUP BY (BNODE("a") AS ?x)',
    'SELECT ?x ?y { BIND(BNODE("a") AS ?x) OPTIONAL { BIND(BNODE("a") AS ?y) FILTER(?x = ?y) } }',
)


def shape(rows):
    """The table with a number for each blank node, in the order of the rows."""
    numbers = {}
    return [
        tuple(
            numbers.setdefault(value, len(numbers)) if isinstance(value, BNode) else str(value)
            for value in row
        )
        for row in rows
    ]


@pytest.mark.parametrize("query", WITHIN)
def test_within_a_query_it_is_the_node_that_rdflib_gives(query):
    ours, theirs = rt.Graph().query(query), rdflib.Graph().query(query)
    assert shape(ours) == shape(theirs)
    again = rt.Graph().query(query)
    names = [{v for row in rows for v in row if isinstance(v, BNode)} for rows in (ours, again)]
    assert not names[0] & names[1]
    assert all(NEW_NAME.fullmatch(name) for name in names[0])


def test_a_node_of_the_template_is_another_one():
    found = rt.Graph().query(
        'CONSTRUCT { ?x <urn:p> ?y . _:a <urn:p> ?x } { BIND(BNODE("a") AS ?x) BIND(?x AS ?y) }'
    )
    assert len(nodes(found.graph)) == 2


@pytest.mark.parametrize("make", (rdflib.Dataset, rt.Dataset, rt.Store))
def test_each_operation_of_an_update_has_its_own_nodes(make):
    data = make()
    one = 'INSERT { ?x <urn:p> ?v . ?y <urn:q> ?v } WHERE { VALUES ?v { 1 2 } BIND(BNODE("a") AS ?x) BIND(BNODE("a") AS ?y) }'
    data.update(f"{one} ; {one}")
    rows = data.query("SELECT DISTINCT ?x { ?x <urn:p> 1, 2 ; <urn:q> 1, 2 }")
    assert len(list(rows)) == 2
    rows = data.query("SELECT DISTINCT ?x { ?x ?p ?o }")
    assert len(list(rows)) == 2


def test_the_node_of_a_select_can_be_used_in_rdf_xml():
    graph = rt.Graph()
    for number in range(200):
        for row in graph.query(f'SELECT (BNODE("{number}") AS ?x) {{}}'):
            assert NEW_NAME.fullmatch(row[0])
            graph.add((row[0], STREET, Literal(number)))
    assert len(nodes(rt.Graph().parse(data=graph.serialize(format="xml"), format="xml"))) == 200
