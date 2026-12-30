"""A subquery inside `GRAPH ?g` sees one graph at a time, whatever it does and wherever it is.

SPARQL 1.1 (section 18.6) evaluates the group on each named graph alone and then adds `?g`.
The tests do exactly that and compare.
"""

import itertools
import random
from collections import Counter

import pytest
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Graph, Store

E = "urn:e:"
GRAPHS = ("g1", "g2", "g3", "empty")
SEEDS = range(3)

SUBQUERIES = {
    "count": "{ SELECT ?s (COUNT(?x) AS ?n) { ?s :q ?x } GROUP BY ?s }",
    "count-no-key": "{ SELECT (COUNT(?x) AS ?n) { ?s :q ?x } }",
    "count-rows": "{ SELECT (COUNT(*) AS ?n) { ?a :q ?x } }",
    "sum-having": "{ SELECT ?s (SUM(?x) AS ?n) { ?s :q ?x } GROUP BY ?s HAVING(COUNT(?x) > 1) }",
    "plain": "{ SELECT ?s { ?s :q ?x } }",
    "distinct": "{ SELECT DISTINCT ?s { ?s :q ?x } }",
    "distinct-value": "{ SELECT DISTINCT ?x { ?s :q ?x } }",
    "reduced": "{ SELECT REDUCED ?x { ?s :q ?x } }",
    "limit": "{ SELECT ?s ?x { ?s :q ?x } ORDER BY ?s ?x LIMIT 1 }",
    "offset": "{ SELECT ?s ?x { ?s :q ?x } ORDER BY ?s ?x OFFSET 1 }",
    "count-of-limit": "{ SELECT (COUNT(*) AS ?n) { SELECT ?x { ?s :q ?x } LIMIT 2 } }",
    "nested": "{ SELECT ?s (MAX(?n) AS ?m)"
    " { { SELECT ?s (COUNT(?x) AS ?n) { ?s :q ?x } GROUP BY ?s } } GROUP BY ?s }",
    "nested-limit": "{ SELECT ?s"
    " { { SELECT DISTINCT ?s ?x { ?s :q ?x } ORDER BY ?s ?x LIMIT 1 } } }",
    "names-graph": "{ SELECT ?g ?s { ?s :q ?x } }",
    "groups-by-graph": "{ SELECT ?g (COUNT(*) AS ?n) { ?s :q ?x } GROUP BY ?g }",
    "optional": "{ SELECT ?s (COUNT(?x) AS ?n) { ?s :p ?y OPTIONAL { ?s :q ?x } } GROUP BY ?s }",
    "path": "{ SELECT ?s (COUNT(?x) AS ?n) { ?s :q|:p ?x } GROUP BY ?s }",
    "exists": "{ SELECT ?s { ?s :p ?y FILTER EXISTS { ?s :q ?x } } }",
    "values": "{ SELECT ?s (COUNT(*) AS ?n) { VALUES ?s { :s1 :s2 } ?s :q ?x } GROUP BY ?s }",
}
PLACES = {
    "after": "?s :p ?o %s",
    "before": "%s ?s :p ?o",
    "alone": "%s",
    "optional": "?s :p ?o OPTIONAL %s",
    "optional-group": "?s :p ?o OPTIONAL { ?s :p ?z %s }",
    "minus": "?s :p ?o MINUS %s",
    "minus-group": "?s :p ?o MINUS { ?s :p ?z %s }",
    "union": "{ ?s :p ?o } UNION %s",
    "exists": "?s :p ?o FILTER EXISTS { ?s :p ?z %s }",
    "not-exists": "?s :p ?o FILTER NOT EXISTS %s",
    "two": "%s ?s :p ?o OPTIONAL { SELECT ?s (MIN(?x) AS ?w) { ?s :q ?x } GROUP BY ?s }",
    "bind": "?s :p ?o %s BIND(1 AS ?k)",
    # The same value of ?s comes back, also with another one in between.
    "few-rows": "VALUES ?s { :s1 } %s",
    "repeated-keys": "VALUES ?s { :s1 :s2 :s1 :none :s1 } %s",
    "repeated-by-data": "?s :p ?o . ?s :p ?r %s",
}
# How the query chooses its graphs, and how often each of them then comes.
CHOICES = {
    "all": ("", "GRAPH ?g { %s }", {"g1": 1, "g2": 1, "g3": 1, "empty": 1}),
    "from-named": (
        "FROM NAMED :g1 FROM NAMED :empty FROM NAMED :absent",
        "GRAPH ?g { %s }",
        # The query names a graph that the store does not have: an empty graph for the query.
        {"g1": 1, "empty": 1, "absent": 1},
    ),
    "given": ("", "VALUES ?g { :g2 } GRAPH ?g { %s }", {"g2": 1}),
    "given-repeated": (
        "",
        "VALUES ?g { :g1 :g2 :g1 :absent } GRAPH ?g { %s }",
        {"g1": 2, "g2": 1},
    ),
    "given-last": ("", "GRAPH ?g { %s } VALUES ?g { :g3 :g3 :empty }", {"g3": 2, "empty": 1}),
}
# The subquery is outside GRAPH and has ?g in its key, so each graph has its own groups.
GRAPH_IN_KEY = {
    "count": "{ SELECT ?g ?s (COUNT(?x) AS ?n) { GRAPH ?g { ?s :q ?x } } GROUP BY ?g ?s }",
    "count-by-graph": "{ SELECT ?g (COUNT(*) AS ?n) { GRAPH ?g { ?s :q ?x } } GROUP BY ?g }",
    "distinct": "{ SELECT DISTINCT ?g ?s { GRAPH ?g { ?s :q ?x } } }",
    "nested": "{ SELECT ?g (MAX(?n) AS ?m) { SELECT ?g ?s (COUNT(?x) AS ?n)"
    " { GRAPH ?g { ?s :q ?x } } GROUP BY ?g ?s } GROUP BY ?g }",
    "minus": "{ SELECT ?g ?s { GRAPH ?g { ?s :p ?y MINUS { ?s :q ?x } } } }",
}
KEY_PLACES = {
    "after": "GRAPH ?g { ?s :p ?o } %s",
    "before": "%s GRAPH ?g { ?s :p ?o }",
    "optional": "GRAPH ?g { ?s :p ?o } OPTIONAL %s",
    "minus": "GRAPH ?g { ?s :p ?o } MINUS %s",
    "repeated": "VALUES (?g ?s) { (:g1 :s1) (:g2 :s1) (:g1 :s1) (:g1 :s2) (:g2 :s1) } %s",
}


def contents(seed):
    choice = random.Random(seed)
    return {
        graph: [
            (URIRef(E + s), URIRef(E + p), Literal(value))
            for s, p, value in itertools.product(("s1", "s2", "s3"), "pq", range(4))
            if graph != "empty" and choice.random() < 0.35
        ]
        for graph in GRAPHS
    }


def dataset_of(graphs, union=False, dataset_class=Dataset):
    dataset = dataset_class(default_union=union)
    for name, triples in graphs.items():
        graph = dataset.graph(URIRef(E + name))
        for triple in triples:
            graph.add(triple)
    # GRAPH ?g never sees these.
    for s, p in (("s1", "p"), ("s2", "q")):
        dataset.default_context.add((URIRef(E + s), URIRef(E + p), Literal(9)))
    return dataset


def rows(source, where, chosen=""):
    result = source.query(f"PREFIX : <{E}> SELECT * {chosen} {{ {where} }}")
    return Counter(
        frozenset((str(name), str(value)) for name, value in row.items()) for row in result.bindings
    )


def store_of(graphs):
    """A store of these named graphs. The name None is the default graph."""
    store = Store()
    for name, triples in graphs.items():
        if name is not None:
            store.update(f"CREATE GRAPH <{E}{name}>")  # Parsing doesn't keep an empty graph.
        text = " ".join(f"{s.n3()} {p.n3()} {o.n3()} ." for s, p, o in triples)
        store.parse(data=text if name is None else f"<{E}{name}> {{ {text} }}", format="trig")
    return store


def graph_of(triples):
    graph = Graph()
    for triple in triples:
        graph.add(triple)
    return graph


@pytest.mark.parametrize("seed", SEEDS)
@pytest.mark.parametrize("union", [False, True], ids=["default", "union"])
@pytest.mark.parametrize("subquery", SUBQUERIES)
def test_a_subquery_in_a_group_sees_one_graph(subquery, union, seed):
    """A query on a dataset gives equal rows of the right side of a join once, as RDFLib does. How
    often a row comes is only compared for a store, until pull request 453.
    """
    graphs = contents(seed)
    alone = {name: graph_of(triples) for name, triples in graphs.items()}
    compare(dataset_of(graphs, union), alone, subquery, set)


@pytest.mark.parametrize("seed", SEEDS)
@pytest.mark.parametrize("subquery", SUBQUERIES)
def test_a_subquery_in_a_group_of_a_store_sees_one_graph(subquery, seed):
    graphs = contents(seed)
    alone = {name: store_of({None: triples}) for name, triples in graphs.items()}
    compare(store_of(graphs), alone, subquery, Counter)


def compare(dataset, alone, subquery, kind):
    for place, pattern in PLACES.items():
        group = pattern % SUBQUERIES[subquery]
        each = {name: rows(graph, group) for name, graph in alone.items()}
        for choice, (chosen, where, times) in CHOICES.items():
            expected = Counter()
            for name, count in times.items():
                for row, repeated in each["empty" if name == "absent" else name].items():
                    expected[row | {("g", E + name)}] += count * repeated
            found = rows(dataset, where % group, chosen)
            assert kind(found) == kind(expected), (place, choice)


@pytest.mark.parametrize("seed", SEEDS)
@pytest.mark.parametrize("union", [False, True], ids=["default", "union"])
@pytest.mark.parametrize("subquery", GRAPH_IN_KEY)
def test_a_subquery_with_the_graph_in_its_key_keeps_the_graphs_apart(subquery, union, seed):
    graphs = contents(seed)
    dataset = dataset_of(graphs, union)
    # With ?g in every row and key, each graph gives the same rows when it is the only one.
    alone = [dataset_of({name: triples}, union) for name, triples in graphs.items()]
    for place, pattern in KEY_PLACES.items():
        where = pattern % GRAPH_IN_KEY[subquery]
        if place == "repeated":
            where = f"{where} FILTER EXISTS {{ GRAPH ?g {{}} }}"
        expected = sum((rows(one, where) for one in alone), Counter())
        assert rows(dataset, where) == expected, place
