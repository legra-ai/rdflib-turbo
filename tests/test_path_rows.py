"""A property path gives a row for each way between two nodes, as in RDFLib (SPARQL 1.1, 18.4)."""

import pytest
from pyshacl_turbo import validate
from rdflib import Graph, URIRef
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Dataset
from rdflib_turbo import Graph as TurboGraph

DATA = (
    "@prefix : <urn:x:> . :a :p :m, :n, :b ; :q :b ; :r :b . :m :q :b . "
    ":n :q :b ; :r :b . :b :p :b ."
)
PATHS = [
    ":q|:r",
    ":q|:q",
    ":p/(:q|:r)",
    "(:p/:q)|(:q|:r)",
    "(:p|:q)/(:q|:r)",
    ":p|^:p",
    "^(:q|:r)",
    "!:z",
    "!(:p|:q)",
    "(:q|:r)*",
    "(:q|:r)+",
    "(:q|:r)?",
]
FORMS = [
    "?s {path} ?e",
    ":a {path} ?e",
    "?s {path} :b",
    ":a {path} :b",
    ":b {path} :b",
    ":b {path} :a",
    "VALUES (?s ?e) {{ (:a :b) (:b :b) (:b :a) }} ?s {path} ?e",
]


def rows(graph, query, **options):
    return sorted(
        sorted((str(name), value.n3()) for name, value in row.items())
        for row in graph.query(query, **options).bindings
    )


def test_a_path_on_a_cycle_gives_each_end_once():
    """RDFLib gives the known end twice."""
    graph = TurboGraph().parse(data="<urn:a> <urn:p> <urn:b> . <urn:b> <urn:p> <urn:a> .")
    for pattern in ("<urn:a> <urn:p>* ?x", "?x <urn:p>* <urn:a>", "<urn:a> <urn:p>+ ?x"):
        found = [str(row.x) for row in graph.query(f"SELECT ?x {{ {pattern} }}")]
        assert sorted(found) == ["urn:a", "urn:b"], pattern


@pytest.mark.parametrize(("path", "number"), [("!^:p", 5), ("!(:p|^:p)", 10), ("!(:z|^:z)", 18)])
def test_a_negated_path_in_both_directions(path, number):
    """RDFLib raises an exception; the W3C tests nps_inverse and nps_direct_and_inverse have it."""
    graph = TurboGraph().parse(data=DATA, format="turtle")
    namespaces = {"": "urn:x:"}
    assert len(rows(graph, f"SELECT * {{ ?s {path} ?e }}", initNs=namespaces)) == number


@pytest.mark.parametrize("path", PATHS)
def test_paths_give_the_rows_of_rdflib(path):
    ours, original = (kind().parse(data=DATA, format="turtle") for kind in (TurboGraph, Graph))
    namespaces = {"": "urn:x:"}
    for form in FORMS:
        query = f"SELECT * {{ {form.format(path=path)} }}"
        expected = rows(original, query, initNs=namespaces)
        assert rows(ours, query, initNs=namespaces) == expected, query
        assert rows(ours, prepareQuery(query, initNs=namespaces)) == expected, query
        given = {"e": URIRef("urn:x:b")}
        assert rows(ours, query, initNs=namespaces, initBindings=given) == rows(
            original, query, initNs=namespaces, initBindings=given
        ), query


def test_a_statement_in_two_graphs_counts_once_in_their_union():
    dataset = Dataset(default_union=True)
    for name in ("urn:x:g", "urn:x:h"):
        dataset.graph(URIRef(name)).parse(data=DATA, format="turtle")
    query = "PREFIX : <urn:x:> SELECT * { %s }"
    for pattern in (":a :q|:r :b", ":a :q|:r ?e", "?s :q|:r :b FILTER(?s = :a)"):
        assert len(rows(dataset, query % pattern)) == 2, pattern
        assert len(rows(dataset, query % f"GRAPH ?g {{ {pattern} }}")) == 4, pattern


def test_a_shape_that_counts_over_a_path_finds_the_violation():
    shapes = """
        @prefix : <urn:x:> . @prefix sh: <http://www.w3.org/ns/shacl#> .
        :Shape a sh:NodeShape ; sh:targetNode :a ; sh:sparql [ sh:select '''
            SELECT $this (COUNT(?o) AS ?n) { $this <urn:x:q>|<urn:x:r> ?o }
            GROUP BY $this HAVING(COUNT(?o) > 1)''' ] .
    """
    data = TurboGraph().parse(data=DATA, format="turtle")
    conforms, _, _ = validate(data, shacl_graph=TurboGraph().parse(data=shapes, format="turtle"))
    assert not conforms
