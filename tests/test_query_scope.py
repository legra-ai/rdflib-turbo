"""Groups, OPTIONAL and subqueries see their own variables only (SPARQL 1.1, 18.2.1).

Every query runs without given variables, with one that it does not use, and with ?v given.
"""

import pytest
from rdflib import BNode, Graph, Literal, URIRef
from rdflib_turbo import Graph as TurboGraph
from rdflib_turbo import StoreDataset

DATA = "@prefix : <urn:> . :x :p 1, 2, 3, 4 ; :q 1, 2, 3 ."
# The query, its rows, and its rows for ?v = 2.
QUERIES = [
    ("SELECT * { :x :q ?v . { BIND(?v + 1 AS ?z) } }", ["v=1", "v=2", "v=3"], ["v=2 z=3"]),
    ("SELECT * { :x :q ?v . { BIND(?v AS ?z) } }", ["v=1", "v=2", "v=3"], ["v=2 z=2"]),
    (
        "SELECT * { :x :q ?v . { :x :p ?v BIND(?v + 1 AS ?z) } }",
        ["v=1 z=2", "v=2 z=3", "v=3 z=4"],
        ["v=2 z=3"],
    ),
    ("SELECT * { :x :q ?v . { :x :p ?w FILTER(?w = ?v) } }", [], ["v=2 w=2"]),
    (
        "SELECT * { :x :q ?v OPTIONAL { :x :p ?w FILTER(?w = ?v + 1) } }",
        ["v=1 w=2", "v=2 w=3", "v=3 w=4"],
        ["v=2 w=3"],
    ),
    (
        "SELECT * { :x :q ?v . { :x :q ?w FILTER(?w = 1) OPTIONAL { :x :p ?u FILTER(?u = ?v) } } }",
        ["v=1 w=1", "v=2 w=1", "v=3 w=1"],
        ["u=2 v=2 w=1"],
    ),
    (
        "SELECT * { :x :q ?v . { SELECT (COUNT(?w) AS ?n) { :x :p ?w FILTER(?w > ?v) } } }",
        ["n=0 v=1", "n=0 v=2", "n=0 v=3"],
        ["n=2 v=2"],
    ),
    (
        "SELECT ?v { :x :q ?v FILTER EXISTS { BIND(?v + 1 AS ?z) :x :q ?z } }",
        ["v=1", "v=2"],
        ["v=2"],
    ),
]


def rows(graph, query, bindings=None):
    query = "PREFIX : <urn:> " + query
    return sorted(
        " ".join(sorted(f"{name}={term}" for name, term in row.asdict().items()))
        for row in graph.query(query, initBindings=bindings)
    )


@pytest.mark.parametrize("query,expected,given", QUERIES)
@pytest.mark.parametrize("factory", [TurboGraph, StoreDataset])
def test_a_group_sees_its_own_variables_and_the_given_ones(factory, query, expected, given):
    graph = factory().parse(data=DATA, format="turtle")
    assert rows(graph, query) == expected
    assert rows(graph, query, {}) == expected
    assert rows(graph, query, {"other": Literal(1)}) == expected
    assert rows(graph, query, {"v": Literal(2)}) == given


def test_an_update_uses_the_same_scope():
    graph = TurboGraph().parse(data=DATA, format="turtle")
    update = "PREFIX : <urn:> INSERT { :x :r ?z } WHERE { :x :q ?v . { BIND(?v + 1 AS ?z) } }"
    graph.update(update)
    assert not list(graph.objects(URIRef("urn:x"), URIRef("urn:r")))
    graph.update(update, initBindings={"v": Literal(2)})
    assert list(graph.objects(URIRef("urn:x"), URIRef("urn:r"))) == [Literal(3)]


@pytest.mark.parametrize("path", [":p*", ":p?", "(:p|:q)*", "^:p*"])
def test_a_fixed_term_reaches_itself(path):
    graph = TurboGraph().parse(data=DATA, format="turtle")
    reference = Graph().parse(data=DATA, format="turtle")
    for query in [f"SELECT * {{ :absent {path} ?o }}", f"SELECT * {{ ?o {path} :absent }}"]:
        assert rows(graph, query) == rows(reference, query) == ["o=urn:absent"]
    query, given = f"SELECT ?o {{ ?s {path} ?o }}", {"s": URIRef("urn:absent")}
    assert rows(graph, query, given) == rows(reference, query, given) == ["o=urn:absent"]


def test_queries_that_were_refused():
    graph = TurboGraph().parse(data=DATA, format="turtle")
    assert rows(graph, "SELECT (TRUE && !False AS ?v) {}") == ["v=true"]
    query = "SELECT (COUNT(?w) AS ?n) (?n + 1 AS ?next) { :x :p ?w }"
    assert rows(graph, query) == ["n=4 next=5"]
    query = (
        "PREFIX : <urn:> CONSTRUCT { ?s :rank ?rank } { ?s ?p ?o } GROUP BY ?s "
        "VALUES (?s ?rank) { (:x 1) (:y 2) }"
    )
    assert list(graph.query(query)) == [(URIRef("urn:x"), URIRef("urn:rank"), Literal(1))]
    assert graph.query("ASK { ?s ?p ?o } GROUP BY ?s HAVING(COUNT(*) > 6)").askAnswer


def test_a_label_gives_a_new_blank_node_in_each_row():
    graph = TurboGraph().parse(data=DATA, format="turtle")
    query = 'SELECT (BNODE("a") AS ?x) (BNODE("a") AS ?y) (BNODE("b") AS ?z) { <urn:x> <urn:q> ?v }'
    result = list(graph.query(query))
    assert all(row.x == row.y and isinstance(row.x, BNode) for row in result)
    assert len({node for row in result for node in row}) == 6


def test_a_row_of_values_stays_without_a_match_in_optional():
    graph = Graph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")
    query = "SELECT ?s ?o { VALUES ?s { <urn:a> <urn:absent> } OPTIONAL { ?s <urn:p> ?o } }"
    rows = {(str(row.s), row.o and row.o.toPython()) for row in graph.query(query)}
    assert rows == {("urn:a", 1), ("urn:absent", None)}
