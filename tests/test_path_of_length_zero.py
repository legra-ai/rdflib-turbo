"""A path with `*` or `?` from a fixed term reaches that term, also if the data doesn't have it.

SPARQL 1.1, 18.4: `eval(D(G), path(X:term, ZeroOrOnePath(P), Y:var))` contains `(Y, X)` for
every term, and `ZeroOrMorePath` starts with the term itself. Only between two variables does
it take the nodes of the graph.
"""

import pyshacl_turbo
import pytest
import rdflib.graph
from rdflib import Graph, Literal, URIRef
from rdflib.namespace import SH
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Dataset, Store

DATA = """@prefix : <http://e/> . :a :p :b . :b :p :c .
:g { :x :p :y } :h { :y :p :z . :only :q :z }"""
PREFIX = "PREFIX : <http://e/> "
N = URIRef("http://e/n")
ZERO = [":p*", ":p?", "(:p|:q)*", "^:p*", "(^:p)?", "(:p?/:q?)*"]


@pytest.fixture(params=["memory", "disk"])
def data(request, tmp_path):
    if request.param == "memory":
        dataset = Dataset()
        dataset.parse(data=DATA, format="trig")
        yield dataset
        return
    store = Store(str(tmp_path / "store"))
    store.parse(data=DATA, format="trig")
    yield Dataset(store=store)
    store.close()


def short(term):
    return None if term is None else term.n3().replace("<http://e/", ":").replace(">", "")


def rows(dataset, pattern, given=None, query=None):
    result = dataset.query(query or f"{PREFIX}SELECT * {{ {pattern} }}", initBindings=given)
    return sorted(
        " ".join(f"{name}={short(row.get(name))}" for name in sorted(result.vars) if row.get(name))
        for row in result.bindings
    )


@pytest.mark.parametrize("path", ZERO)
def test_a_fixed_term_reaches_itself(data, path):
    assert rows(data, f":n {path} ?z") == ["z=:n"]
    assert rows(data, f"?z {path} :n") == ["z=:n"]
    assert rows(data, f'?z {path} "text"@en') == ['z="text"@en']
    # A node of a named graph is not in the default graph.
    assert rows(data, f":only {path} ?z") == ["z=:only"]
    assert len(rows(data, f":n {path} :n")) == 1
    assert rows(data, f":n {path} :m") == rows(data, f":n {path} :a") == []


@pytest.mark.parametrize("path", [":p+", "^:p+", ":p", "!:p", ":p+/:q*"])
def test_a_longer_path_needs_a_statement(data, path):
    for pattern in (f":n {path} ?z", f"?z {path} :n", f":n {path} :n"):
        assert rows(data, pattern) == rows(data, f"GRAPH ?g {{ {pattern} }}") == []


@pytest.mark.parametrize("path", ZERO)
def test_in_a_named_graph(data, path):
    assert rows(data, f"GRAPH :g {{ :n {path} ?z }}") == ["z=:n"]
    each = ["g=:g z=:n", "g=:h z=:n"]
    assert rows(data, f"GRAPH ?g {{ :n {path} ?z }}") == each
    assert rows(data, f"GRAPH ?g {{ ?z {path} :n }}") == each
    assert rows(data, f"GRAPH ?g {{ :n {path} :n }}") == ["g=:g", "g=:h"]
    assert rows(data, f"GRAPH ?g {{ :n {path} :m }}") == []
    # The node is only in one of the graphs.
    only = [row for row in rows(data, f"GRAPH ?g {{ :only {path} ?z }}") if row != "g=:h z=:z"]
    assert only == ["g=:g z=:only", "g=:h z=:only"]
    # A graph that does not exist has no rows (SPARQL 1.1, 18.6).
    assert rows(data, f"GRAPH :absent {{ :n {path} ?z }}") == []
    assert rows(data, f"GRAPH :absent {{ :n {path} :n }}") == []
    assert rows(data, f"VALUES ?g {{ :absent :g }} GRAPH ?g {{ :n {path} ?z }}") == ["g=:g z=:n"]


@pytest.mark.parametrize("path", ZERO)
def test_a_given_value_is_a_fixed_term(data, path):
    given = {"s": N}
    assert rows(data, f"?s {path} ?z", given) == ["s=:n z=:n"]
    assert rows(data, f"?z {path} ?s", given) == ["s=:n z=:n"]
    assert rows(data, f"?s {path} ?s", given) == ["s=:n"]
    assert rows(data, f"?s {path} ?z", {"s": Literal("7")}) == ['s="7" z="7"']
    assert rows(data, f"GRAPH ?g {{ ?s {path} ?z }}", given) == ["g=:g s=:n z=:n", "g=:h s=:n z=:n"]


@pytest.mark.parametrize("path", ZERO)
def test_a_value_from_a_join_must_be_a_node_of_the_graph(data, path):
    """There the path is between two variables, which take the nodes of the graph (18.4)."""
    for pattern in (
        f"VALUES ?s {{ :n }} ?s {path} ?z",
        f"?s {path} ?z VALUES ?s {{ :n }}",
        f"BIND(:n AS ?s) {{ ?s {path} ?z }}",
    ):
        assert rows(data, pattern) == []
    assert "s=:a z=:a" in rows(data, f"VALUES ?s {{ :a }} ?s {path} ?z")


@pytest.mark.parametrize("path", ZERO)
def test_exists_puts_the_outer_value_into_the_path(data, path):
    outer = "VALUES ?s { :n }"
    assert rows(data, f"{outer} FILTER EXISTS {{ ?s {path} ?z }}") == ["s=:n"]
    assert rows(data, f"{outer} FILTER NOT EXISTS {{ ?z {path} ?s }}") == []
    assert rows(data, f"{outer} FILTER NOT EXISTS {{ :n {path} ?s }}") == []


@pytest.mark.parametrize("path", [":p*", ":p?", "(:p|:q)*"])
def test_a_prepared_query(data, path):
    fixed = prepareQuery(f"{PREFIX}SELECT * {{ :n {path} ?z }}")
    assert rows(data, "", query=fixed) == ["z=:n"]
    given = prepareQuery(f"{PREFIX}SELECT * {{ ?s {path} ?z }}")
    assert "z=:n" in rows(data, "", {"s": N}, given)[0]


CONDITIONS = [
    "?y :p ?x FILTER NOT EXISTS { :n PATH ?z }",
    "?y :p ?x FILTER NOT EXISTS { ?z PATH :n }",
    "?y :p ?x MINUS { ?y :p ?x . :n PATH ?z }",
    "?y :p ?x OPTIONAL { :n PATH ?z } FILTER(!BOUND(?z))",
    "?y :p ?x { SELECT (COUNT(*) AS ?c) { :n PATH ?z } } FILTER(?c = 0)",
]


@pytest.mark.parametrize("path", ZERO)
@pytest.mark.parametrize("condition", CONDITIONS)
def test_an_update_keeps_what_the_path_protects(data, condition, path):
    before = set(data.quads())
    for where in (condition, f"GRAPH :g {{ {condition} }}"):
        data.update(f"{PREFIX}DELETE {{ ?y :p ?x }} WHERE {{ {where.replace('PATH', path)} }}")
        assert set(data.quads()) == before


@pytest.mark.parametrize("condition", CONDITIONS)
def test_an_update_deletes_where_there_is_no_path(data, condition):
    data.update(f"{PREFIX}DELETE {{ ?y :p ?x }} WHERE {{ {condition.replace('PATH', ':p+')} }}")
    assert not list(data.default_context)


def test_a_shape_finds_a_target_that_is_not_in_the_data():
    shapes = """@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
        :ByPath a sh:NodeShape ; sh:targetNode :n ;
            sh:property [ sh:path [ sh:zeroOrMorePath :p ] ; sh:maxCount 0 ] .
        :BySparql a sh:NodeShape ; sh:targetNode :n ;
            sh:sparql [ sh:select "SELECT $this ?value { $this <http://e/p>* ?value }" ] ."""
    _, report, text = pyshacl_turbo.validate(
        Graph().parse(data="@prefix : <http://e/> . :a :p :b .", format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
    )
    assert isinstance(report, Graph), text
    assert len(list(report.subjects(SH.focusNode, N))) == 2, text
    assert list(report.objects(None, SH.value)) == [N]


def test_the_answers_are_those_of_rdflib(data):
    reference = rdflib.graph.Dataset()
    reference.parse(data=DATA, format="trig")
    for path in ZERO[:-1]:
        for pattern in (f":n {path} ?z", f"?z {path} :n", f":a {path} ?z", f"?z {path} 7"):
            for around in ("%s", "GRAPH :g { %s }", "GRAPH ?g { %s }"):
                assert rows(data, around % pattern) == rows(reference, around % pattern)
