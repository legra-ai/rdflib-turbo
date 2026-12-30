"""`GRAPH ?g` evaluates its group once for each named graph (SPARQL 1.1, section 18.6)."""

import pytest
from rdflib import Literal, URIRef
from rdflib.graph import Dataset as OriginalDataset
from rdflib_turbo import Dataset, Store, StoreDataset

E = "http://e/"
DATA = {"g1": ["a p b"], "g2": ["a p b", "c p g2"], "empty": []}


@pytest.fixture
def dataset():
    result = StoreDataset()
    result.default_context.add(tuple(URIRef(E + name) for name in "dpd"))
    for name, triples in DATA.items():
        graph = result.graph(URIRef(E + name))
        for triple in triples:
            graph.add(tuple(URIRef(E + part) for part in triple.split()))
    return result


def rows(dataset, query, **options):
    result = dataset.query(f"PREFIX : <{E}> {query}", **options)
    return sorted(
        " ".join(
            f"{name}={str(value).removeprefix(E)}"
            for name, value in sorted(row.asdict().items())
            if value is not None
        )
        for row in result
    )


@pytest.mark.parametrize(
    ("group", "expected"),
    [
        ("GRAPH ?g { ?s :p ?o FILTER(?g = :g1) }", []),
        ("GRAPH ?g { ?s :p ?o } FILTER(?g = :g1)", ["g=g1 o=b s=a"]),
        ("GRAPH ?g { :a :p ?o BIND(?g AS ?n) }", ["g=g1 o=b", "g=g2 o=b"]),
        ("GRAPH ?g { ?s :p :b OPTIONAL { ?x :p ?g } }", ["g=g2 s=a x=c"]),
        ("GRAPH ?g { ?s :p :b MINUS { ?x :p :b } }", ["g=g1 s=a", "g=g2 s=a"]),
        ("GRAPH ?g { ?s :p ?o MINUS { ?s :p :b } }", ["g=g2 o=g2 s=c"]),
        (
            "GRAPH ?g { SELECT (COUNT(*) AS ?c) { ?s :p ?o } }",
            ["c=0 g=empty", "c=1 g=g1", "c=2 g=g2"],
        ),
        (
            "GRAPH ?g { SELECT ?s { ?s :p ?o } ORDER BY ?s LIMIT 1 }",
            ["g=g1 s=a", "g=g2 s=a"],
        ),
        (
            "GRAPH ?g { VALUES (?g ?x) { (UNDEF 1) (:g1 2) (:none 3) } }",
            ["g=empty x=1", "g=g1 x=1", "g=g1 x=2", "g=g2 x=1"],
        ),
        ("GRAPH :none { VALUES ?x { 1 } }", []),
        ("GRAPH :none { SELECT (COUNT(*) AS ?c) { ?s :p ?o } }", []),
        (
            "GRAPH ?g { GRAPH ?h { :c :p ?o } }",
            ["g=empty h=g2 o=g2", "g=g1 h=g2 o=g2", "g=g2 h=g2 o=g2"],
        ),
    ],
)
def test_a_group_sees_one_graph_at_a_time(dataset, group, expected):
    assert rows(dataset, f"SELECT * {{ {group} }}") == expected
    assert rows(dataset, f"SELECT * {{ {group} }}", initBindings={}) == expected


def test_a_given_graph_name_selects_that_graph(dataset):
    count = "SELECT * { GRAPH ?g { SELECT (COUNT(*) AS ?c) { ?s :p ?o } } }"
    given = dataset.query(f"PREFIX : <{E}> {count}", initBindings={"g": URIRef(E + "g2")})
    assert [row.c.toPython() for row in given] == [2]
    assert rows(dataset, count, initBindings={"g": URIRef(E + "none")}) == []


def test_naming_a_graph_twice_does_not_repeat_its_rows(dataset):
    query = "SELECT * FROM NAMED :g1 FROM NAMED :g1 { GRAPH ?g { ?s :p ?o } }"
    assert rows(dataset, query) == ["g=g1 o=b s=a"]


@pytest.mark.parametrize("inside", [":absent :p* ?z", ":absent :p? ?z", ":c :p ?z", ":c :p* ?z"])
def test_minus_in_a_graph_does_not_share_the_graph_name(dataset, inside):
    """The two sides share no variable, so MINUS removes nothing (SPARQL 1.1, 18.5)."""
    group = f"GRAPH ?g {{ ?y :p ?x MINUS {{ {inside} }} }}"
    kept = ["g=g1 x=b y=a", "g=g2 x=b y=a", "g=g2 x=g2 y=c"]
    assert rows(dataset, f"SELECT * {{ {group} }}") == kept
    dataset.update(f"PREFIX : <{E}> DELETE {{ GRAPH ?g {{ ?y :p ?x }} }} WHERE {{ {group} }}")
    assert rows(dataset, "SELECT * { GRAPH ?g { ?y :p ?x } }") == []


def test_minus_does_not_use_the_rows_of_another_graph():
    """MINUS reads its right side once, but once for each graph."""
    dataset = StoreDataset()
    for name, objects in {"g1": "bc", "g2": "cc"}.items():
        for subject, value in zip("ab", objects, strict=True):
            dataset.graph(URIRef(E + name)).add(
                tuple(URIRef(E + part) for part in (subject, "p", value))
            )
    right = "{ ?y :p ?v { BIND(:a AS ?y) } }"
    query = f"SELECT ?g ?y ?v {{ GRAPH ?g {{ ?y :p ?x OPTIONAL {{ ?v :p ?w MINUS {right} }} }} }}"
    assert rows(dataset, query) == [
        "g=g1 v=a y=a",
        "g=g1 v=a y=b",
        "g=g2 v=a y=a",
        "g=g2 v=a y=b",
        "g=g2 v=b y=a",
        "g=g2 v=b y=b",
    ]


def test_updates_change_only_what_their_groups_find(dataset):
    dataset.update(
        f"""PREFIX : <{E}>
        INSERT {{ GRAPH :sizes {{ ?g :size ?c }} }}
        WHERE {{ GRAPH ?g {{ SELECT (COUNT(*) AS ?c) {{ ?s :p ?o }} }} }}"""
    )
    sizes = dataset.graph(URIRef(E + "sizes"))
    assert {(str(s).removeprefix(E), o.toPython()) for s, _, o in sizes} == {
        ("g1", 1),
        ("g2", 2),
        ("empty", 0),
    }
    dataset.update(
        f"""PREFIX : <{E}>
        DELETE {{ GRAPH ?g {{ ?s :p ?o }} }}
        WHERE {{ GRAPH ?g {{ ?s :p ?o MINUS {{ ?x :p :g2 }} }} }}"""
    )
    # Nothing in the group shares a variable with MINUS, so it removes no row.
    assert [len(dataset.graph(URIRef(E + name))) for name in ("g1", "g2")] == [0, 0]


@pytest.mark.parametrize(
    ("group", "row"),
    [
        ("", ""),
        ("{} MINUS { ?s :p ?o }", ""),
        ("VALUES ?s { :a }", " s=a"),
        ("BIND(1 AS ?x)", " x=1"),
        ("FILTER(!BOUND(?g))", ""),
        ("FILTER(BOUND(?g))", None),
        ("OPTIONAL { ?s :none ?o }", ""),
        ("SELECT (COUNT(*) AS ?x) {}", " x=1"),
        ("SELECT (1 AS ?x) {}", " x=1"),
        ("SELECT ?none { VALUES ?s { :a } }", ""),
        ("GRAPH :g1 { VALUES ?s { :a } }", " s=a"),
    ],
)
def test_a_group_that_reads_no_triple_has_its_rows_in_each_graph(dataset, group, row):
    original = OriginalDataset()
    for name in DATA:
        original.graph(URIRef(E + name))
    expected = [] if row is None else sorted(f"g={name}{row}" for name in DATA)
    query = f"SELECT * {{ GRAPH ?g {{ {group} }} }}"
    assert rows(dataset, query) == expected
    assert rows(original, query) == expected
    for query in (f"VALUES ?g {{ :none }} GRAPH ?g {{ {group} }}", f"GRAPH :none {{ {group} }}"):
        assert rows(dataset, f"SELECT * {{ {query} }}") == []


# Each form asks for a ?v that has both a :q and a :p. Every graph has only one of the two.
APART = {
    "join": "?v :q ?z { SELECT ?v { ?v :p ?x } }",
    "first": "{ SELECT ?v { ?v :p ?x } } ?v :q ?z",
    "distinct": "?v :q ?z { SELECT DISTINCT ?v { ?v :p ?x } }",
    "limit": "?v :q ?z { SELECT ?v { ?v :p ?x } LIMIT 1 }",
    "group": "?v :q ?z { SELECT ?v (COUNT(*) AS ?n) { ?v :p ?x } GROUP BY ?v }",
    "optional": "?v :q ?z OPTIONAL { SELECT ?v ?x { ?v :p ?x } } FILTER(BOUND(?x))",
    "exists": "?v :q ?z FILTER EXISTS { { SELECT ?v { ?v :p ?x } } }",
}
# These keep ?v, because the graph has no :p for it.
KEPT = {
    "minus": "?v :q ?z MINUS { SELECT ?v { ?v :p ?x } }",
    "not-exists": "?v :q ?z FILTER NOT EXISTS { { SELECT ?v { ?v :p ?x } } }",
}
# The subquery names the graphs that it reads, so it finds ?v in g2.
NESTED = {
    "other-name": "?v :q ?z { SELECT ?v { GRAPH ?h { ?v :p ?x } } }",
    "same-name": "?v :q ?z { SELECT ?v { GRAPH ?g { ?v :p ?x } } }",
    "fixed-name": "?v :q ?z { SELECT ?v { GRAPH :g2 { ?v :p ?x } } }",
}


@pytest.mark.parametrize("dataset_class", [Dataset, StoreDataset])
@pytest.mark.parametrize("given", [None, "g1", "g2"])
@pytest.mark.parametrize(
    ("group", "found"),
    [
        *(pytest.param(group, False, id=name) for name, group in APART.items()),
        *(pytest.param(group, True, id=name) for name, group in (KEPT | NESTED).items()),
    ],
)
def test_a_subquery_without_the_graph_name_reads_the_graph_of_its_group(
    dataset_class, group, found, given
):
    """A subquery that doesn't return ?g once read every named graph, and DELETE used its rows."""
    dataset = dataset_class()
    dataset.graph(URIRef(E + "g1")).add((URIRef(E + "a"), URIRef(E + "q"), Literal(1)))
    dataset.graph(URIRef(E + "g2")).add((URIRef(E + "a"), URIRef(E + "p"), Literal(2)))
    if given == "g2" or (given == "g1" and group == NESTED["same-name"]):
        # An initial value counts in the whole query, so ?g is g1 in the subquery too.
        found = False
    options = {} if given is None else {"initBindings": {"g": URIRef(E + given)}}
    where = f"{{ GRAPH ?g {{ {group} }} }}"
    assert len(rows(dataset, f"SELECT ?g ?v ?z {where}", **options)) == found
    dataset.update(f"PREFIX : <{E}> DELETE {{ GRAPH ?g {{ ?v :q ?z }} }} WHERE {where}", **options)
    assert len(dataset.graph(URIRef(E + "g1"))) == 1 - found
    assert len(dataset.graph(URIRef(E + "g2"))) == 1


@pytest.mark.parametrize(
    ("owner", "group"),
    [
        (Store, "GRAPH ?g { OPTIONAL { ?o :p ?g } }"),
        (StoreDataset, "GRAPH ?g { OPTIONAL { ?o :p ?g } }"),
        # A query on a dataset puts ?o into the second group, as in RDFLib, and has a row.
        (Store, "GRAPH ?g { ?s :p ?o } GRAPH ?g { OPTIONAL { ?o :p ?g } }"),
    ],
)
def test_optional_in_a_graph_finds_a_name_that_is_not_that_of_the_graph(owner, group):
    """The OPTIONAL gives ?g the value g2 (SPARQL 1.1, 18.6), so the row doesn't fit graph g1."""
    dataset = owner()
    dataset.parse(data=f"PREFIX : <{E}> :g1 {{ :g1 :p :g2 }}", format="trig")
    assert rows(dataset, f"SELECT * {{ {group} }}") == []
    dataset.update(f"PREFIX : <{E}> DELETE {{ GRAPH ?g {{ :g1 :p :g2 }} }} WHERE {{ {group} }}")
    assert rows(dataset, "SELECT * { GRAPH ?g { ?s :p ?o } }") == ["g=g1 o=g2 s=g1"]


def test_an_absent_graph_around_other_graphs_has_no_rows(dataset):
    group = "GRAPH :none { { GRAPH ?h { ?s :p ?o } } UNION { ?s :p ?o } }"
    assert rows(dataset, f"SELECT * {{ {group} }}") == []
    query = f"SELECT * {{ {group} VALUES ?g {{ :g1 :none }} MINUS {{ GRAPH :g1 {{ GRAPH ?g {{}} }} }} }}"
    assert rows(dataset, query) == []


# What stands in EXISTS. {this} is what the subquery returns; it hides the other values of the row.
EXISTS_IN_GRAPH = {
    "one-pattern": "SELECT {this} {{ {o} :left ?y }}",
    "limit": "SELECT {this} {{ {o} :left ?y }} LIMIT 1",
    "distinct": "SELECT DISTINCT {this} {{ {o} :left ?y }}",
    "group": "SELECT {this} (COUNT(?y) AS ?n) {{ {o} :left ?y }} GROUP BY {this}",
    "both-values": "SELECT ?y {{ {s} :owner ?z . {o} :left ?y }}",
    "minus": "SELECT ?y {{ {o} :left ?y MINUS {{ ?a :none ?b }} }} LIMIT 1",
    "nested": "SELECT ?y {{ {s} :type ?z {{ SELECT ?y {{ {o} :left ?y }} LIMIT 1 }} }}",
}
EXISTS_AFTER_GRAPH = {
    **{name: f"GRAPH {{g}} {{{{ {text} }}}}" for name, text in EXISTS_IN_GRAPH.items()},
    **{
        f"{name}-around": f"SELECT ?k {{{{ GRAPH {{g}} {{{{ {text} }}}} }}}}"
        for name, text in EXISTS_IN_GRAPH.items()
    },
    "other-graph": "SELECT ?y {{ GRAPH ?h {{ SELECT ?y {{ {o} :left ?y }} LIMIT 1 }} }}",
    "only-the-graph": "SELECT ?k {{ GRAPH {g} {{ SELECT ?x {{ ?x :left ?y }} LIMIT 1 }} }}",
}
LEAVING = """@prefix : <http://e/> .
    :g1 { :a :type :Doc ; :owner :p1 . :b :type :Doc ; :owner :p2 . :p1 :left 1 . }
    :g2 { :a :type :Doc ; :owner :p1 . :b :type :Doc ; :owner :p2 . :p2 :left 1 . }
    :g3 { :a :type :Doc ; :owner :p2 . :p1 :stays 1 . }"""


@pytest.mark.parametrize("owner", [Store, StoreDataset, Dataset])
@pytest.mark.parametrize("word", ["EXISTS", "NOT EXISTS"])
@pytest.mark.parametrize(
    ("place", "exists"),
    [
        *(pytest.param("in", text, id=f"in-{name}") for name, text in EXISTS_IN_GRAPH.items()),
        *(
            pytest.param("after", text, id=f"after-{name}")
            for name, text in EXISTS_AFTER_GRAPH.items()
        ),
    ],
)
def test_a_subquery_in_exists_gets_the_values_of_its_row(owner, word, place, exists):
    """SPARQL 1.1 (18.6) puts the values of the row into the EXISTS. The test does that itself."""
    data = owner()
    data.parse(data=LEAVING, format="trig")
    prefix = f"PREFIX : <{E}>"
    group = "?s :type :Doc . ?s :owner ?o"

    def ask(row):
        # The projection can't have a value, so it gets another variable.
        text = exists.format(g=row[0].n3(), s=row[1].n3(), o=row[2].n3(), this="?y")
        if place == "in":
            text = f"GRAPH {row[0].n3()} {{ {text} }}"
        return bool(data.query(f"{prefix} ASK {{ {text} }}").askAnswer)

    every = {
        tuple(row) for row in data.query(f"{prefix} SELECT ?g ?s ?o {{ GRAPH ?g {{ {group} }} }}")
    }
    assert len(every) == 5
    expected = {row for row in every if ask(row) == (word == "EXISTS")}
    text = exists.format(g="?g", s="?s", o="?o", this="?s")
    condition = f"FILTER {word} {{ {text} }}"
    where = (
        f"GRAPH ?g {{ {group} {condition} }}"
        if place == "in"
        else f"GRAPH ?g {{ {group} }} {condition}"
    )
    assert {tuple(row) for row in data.query(f"{prefix} SELECT ?g ?s ?o {{ {where} }}")} == expected
    data.update(f"{prefix} DELETE {{ GRAPH ?g {{ ?s :owner ?o }} }} WHERE {{ {where} }}")
    kept = data.query(f"{prefix} SELECT ?g ?s ?o {{ GRAPH ?g {{ ?s :owner ?o }} }}")
    assert {tuple(row) for row in kept} == every - expected
