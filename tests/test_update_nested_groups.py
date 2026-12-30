"""A nested group in an update counts as it is without the row outside its braces.

RDFLib evaluates every nested group of an update on its own, as SPARQL 1.1 does. A row outside
that fits none of its rows changes nothing. RDFLib's queries put the values of the outer row into
the group instead, and so do ours, except where a constant gives another value.
"""

import warnings

import pytest
import rdflib_turbo as rdflib

PREFIX = "PREFIX : <http://e/> "
DATA = (
    "@prefix : <http://e/> . :a :p :b . :c :p :d . :e :p :e . "
    ":a :q :r . :c :q :c . :a :p2 1 . :c :p2 2 ."
)


def dataset(data=DATA):
    result = rdflib.Dataset()
    result.parse(data=data, format="trig")
    return result


def deleted(where, **given):
    """The subjects of `:p` that the update deletes."""
    graph = dataset()
    bindings = {name: rdflib.URIRef("http://e/" + value) for name, value in given.items()}
    before = {str(row.y)[-1] for row in graph.query(PREFIX + "SELECT ?y { ?y :p ?x }")}
    graph.update(PREFIX + f"DELETE {{ ?y :p ?x }} WHERE {{ {where} }}", initBindings=bindings)
    after = {str(row.y)[-1] for row in graph.query(PREFIX + "SELECT ?y { ?y :p ?x }")}
    return "".join(sorted(before - after))


def selected(where):
    rows = dataset().query(PREFIX + f"SELECT ?y ?x {{ {where} }}")
    return "".join(sorted({str(row.y)[-1] for row in rows}))


# The group after `?y :p ?x`, what an update deletes, and what a query finds. The query finds
# the rows of RDFLib's queries, which SPARQL 1.1 does not have: see pull request 453.
GROUPS = [
    # BIND
    ("{ BIND(COALESCE(?none, :c) AS ?y) }", "c", "ace"),
    ("{ BIND(COALESCE(?x, :c) AS ?y) }", "c", "ace"),
    ("{ ?y :q ?z BIND(COALESCE(?z, :c) AS ?y2) FILTER(BOUND(?x)) }", "", "ac"),
    ("{ BIND(IF(BOUND(?x), :zz, :c) AS ?y) }", "c", "ace"),
    ("{ BIND(COALESCE(?y2, :c) AS ?y) }", "c", "ace"),
    ("{ BIND(?y AS ?z) BIND(IF(BOUND(?z), :zz, :c) AS ?y) }", "c", "ace"),
    # A group that gives the variable no value fits every row.
    ("{ BIND(?none AS ?x) }", "ace", "ace"),
    ('{ BIND(IRI(CONCAT(STR(?y), "1")) AS ?x) }', "ace", "ace"),
    ("{ BIND(IF(?x = :b, :zz, :c) AS ?y) }", "ace", "ace"),
    # Expressions in a subquery, and braces in braces
    ("{ SELECT (COALESCE(?none, :c) AS ?y) { } }", "c", "ace"),
    ("{ { BIND(COALESCE(?none, :c) AS ?y) } }", "c", "ace"),
    ("{ SELECT ?y { ?y :q ?w FILTER(BOUND(?x)) } }", "", "ac"),
    # FILTER
    ("{ FILTER(BOUND(?y)) }", "", "ace"),
    ("{ ?y :q ?w FILTER(BOUND(?x)) }", "", "ac"),
    ("{ BIND(:c AS ?z) FILTER(BOUND(?x)) }", "", "ace"),
    ("{ BIND(COALESCE(?none, :c) AS ?y) FILTER(BOUND(?x)) }", "", "ace"),
    ("{ VALUES ?z { 1 2 } FILTER(BOUND(?x)) }", "", "ace"),
    # OPTIONAL gives the value.
    ("{ OPTIONAL { ?y :q :c } }", "c", "ace"),
    ("{ ?v :q :c OPTIONAL { ?v :p ?x } }", "c", "c"),
    # It gives the value from anywhere in the data.
    ("{ ?v :p2 ?n OPTIONAL { ?w :q ?y } }", "c", "c"),
    ("{ ?v :p2 ?n OPTIONAL { ?v :zz ?w } OPTIONAL { ?w :q ?y } }", "c", "c"),
    ("{ ?v :p2 ?n OPTIONAL { ?w :q ?y FILTER(?y = :zz) } }", "ace", "ace"),
    ("{ ?v :p2 ?n OPTIONAL { ?y :q ?w . ?y :p2 1 } }", "a", "a"),
    # A filter on a variable of the group itself
    ("{ ?y :q ?w FILTER(?w = :c) }", "c", "c"),
    # The parts of UNION count separately.
    ("{ { ?y :q ?x } UNION { BIND(COALESCE(?none, :c) AS ?y) } }", "c", "ace"),
]


# Here an update still changes too little: the group finds no row with the outer values.
TOO_LITTLE = [
    ("{ FILTER(!BOUND(?y)) }", "", "ace"),
    ("{ ?y :q ?w FILTER(!BOUND(?x) || ?x = :b) }", "a", "ac"),
    ("{ BIND(COALESCE(?none, :c) AS ?y) FILTER(!BOUND(?x)) }", "", "c"),
    ("{ VALUES ?w { :zz } OPTIONAL { ?w :q ?y } }", "ae", "ace"),
    (
        "OPTIONAL { ?y :q ?w { BIND(COALESCE(?none, :zz) AS ?y) } BIND(1 AS ?hit) } "
        "FILTER(!BOUND(?hit))",
        "e",
        "ace",
    ),
    ("MINUS { ?y :q ?w { ?y :q ?v FILTER(BOUND(?w)) } }", "e", "ace"),
]


@pytest.mark.parametrize(("group", "expected", "_found"), GROUPS)
def test_an_update_leaves_out_what_the_group_does_not_give(group, expected, _found):
    assert deleted("?y :p ?x " + group) == expected


@pytest.mark.parametrize(("group", "_expected", "found"), GROUPS)
def test_a_query_still_finds_the_rows_of_rdflib(group, _expected, found):
    """Pull request 453 changes these rows into those of SPARQL 1.1."""
    assert selected("?y :p ?x " + group) == found


@pytest.mark.parametrize(("group", "changed", "right"), TOO_LITTLE)
def test_an_update_that_still_changes_too_little(group, changed, right):
    """Pull request 453 changes these into `right`, which SPARQL 1.1 and RDFLib say."""
    assert changed != right
    assert deleted("?y :p ?x " + group) == changed


@pytest.mark.parametrize("group", [group for group, _, _ in GROUPS + TOO_LITTLE])
def test_a_query_shows_at_least_what_the_update_changes(group):
    """So the WHERE of an update can be tried as a query first. In RDFLib it can show less."""
    where = "?y :p ?x " + group
    assert set(deleted(where)) <= set(selected(where))


# A query with the same WHERE does not show everything here, each for its own reason.
MORE_THAN_THE_QUERY = {
    "a count of fewer rows": (
        "?y :p ?x { SELECT (COUNT(*) AS ?n) "
        "{ ?v :p ?w { BIND(COALESCE(?none, :c) AS ?v) } } } FILTER(?n = 1)",
        "ace",
        "",
    ),
}


@pytest.mark.parametrize("reason", MORE_THAN_THE_QUERY)
def test_an_update_that_changes_more_than_the_query_shows(reason):
    where, changed, shown = MORE_THAN_THE_QUERY[reason]
    assert (deleted(where), selected(where)) == (changed, shown)


@pytest.mark.parametrize(
    ("group", "given", "expected"),
    [
        ("{ BIND(COALESCE(?none, :c) AS ?y) }", {"y": "a"}, ""),
        ("{ BIND(COALESCE(?none, :c) AS ?y) }", {"y": "c"}, "c"),
        ("{ BIND(COALESCE(?x, :c) AS ?y) }", {"unused": "a"}, "c"),
        ("{ BIND(COALESCE(?none, :c) AS ?z) }", {"z": "a"}, ""),
        ("{ FILTER(BOUND(?y)) }", {"y": "a"}, "a"),
        ("{ FILTER(BOUND(?x)) }", {"y": "a"}, ""),
    ],
)
def test_initial_values_are_known_in_the_group(group, given, expected):
    assert deleted("?y :p ?x " + group, **given) == expected


@pytest.mark.parametrize(
    ("group", "expected"),
    [
        # A new value fits no row.
        ("{ BIND(UUID() AS ?x) }", ""),
        # Such a group is not evaluated a second time, so it works as before. Pull request 453
        # leaves out these rows: RDFLib and SPARQL 1.1 say "" and "c".
        ("{ BIND(UUID() AS ?id) FILTER(BOUND(?x)) }", "ace"),
        ("{ BIND(BNODE() AS ?id) BIND(COALESCE(?none, :c) AS ?y) }", "ace"),
        ("{ BIND(IF(BOUND(?none), :c, UUID()) AS ?id) }", "ace"),
        ("{ BIND(RAND() AS ?r) FILTER(?r >= 0) }", "ace"),
        ("{ BIND(NOW() AS ?now) FILTER(BOUND(?now)) }", "ace"),
    ],
)
def test_functions_that_give_another_value_each_time(group, expected):
    assert deleted("?y :p ?x " + group) == expected


def test_a_group_is_evaluated_for_the_graph_around_it():
    data = (
        "@prefix : <http://e/> . :g1 { :a :p 1 . :a :q :a . } :g2 { :a :p 2 . :b :q :b . } "
        ":g3 { :b :p 3 . :b :q :b . }"
    )
    graph = dataset(data)
    graph.update(
        PREFIX + "DELETE { GRAPH ?g { ?s :p ?o } } WHERE { GRAPH ?g { ?s :p ?o "
        "{ ?s :q ?w BIND(COALESCE(?none, ?w) AS ?v) } } }"
    )
    left = {str(row.o) for row in graph.query(PREFIX + "SELECT ?o { GRAPH ?g { ?s :p ?o } }")}
    assert left == {"2"}
    # The group finds `:b` in another graph only, so `:a` in g2 has no row there.
    graph = dataset(data)
    graph.update(
        PREFIX + "DELETE { GRAPH ?g { ?s :p ?o } } WHERE { GRAPH ?g { ?s :p ?o "
        "{ ?w :q ?w BIND(COALESCE(?none, ?w) AS ?s) } } }"
    )
    left = {str(row.o) for row in graph.query(PREFIX + "SELECT ?o { GRAPH ?g { ?s :p ?o } }")}
    assert left == {"2"}


@pytest.mark.parametrize(
    "before", ["?s :q ?k", "{ SELECT ?s { ?s :q ?k } }", "{ SELECT * { ?s :q ?k } }"]
)
@pytest.mark.parametrize(
    ("optional", "given", "deleted"),
    [
        ("?z :p ?o", {"z": "none"}, 2),
        ("?z :p ?o", {"z": "a"}, 1),
        ("?z :p ?o FILTER(?z = ?c)", {"c": "none"}, 2),
        ("?z :p ?o FILTER(?z = ?c)", {"c": "a"}, 1),
        ("?w :p ?o . ?w :q ?z", {"w": "none"}, 2),
        ("?z :p ?o", {"o": "none"}, 0),
    ],
)
def test_an_optional_of_the_group_keeps_the_initial_values(before, optional, given, deleted):
    data = ":a :p :x . :b :p :y . :a :q 1 . :b :q 2 ."
    where = f"?s :p ?o {{ {before} OPTIONAL {{ {optional} }} }}"
    assert changes(data, f"DELETE {{ ?s :p ?o }} WHERE {{ {where} }}", given) == (deleted, 0)


def test_a_group_beside_a_minus_with_a_group():
    """Before the group was repaired, the repaired MINUS made this delete more than 0.2.77."""
    where = "?s ?p ?o { BIND(COALESCE(?x, :c) AS ?s) } MINUS { ?s ?p ?o { BIND(1 AS ?o) } }"
    graph = dataset("@prefix : <http://e/> . :a :p 1 . :b :p 2 . :c :p 3 . :c :p 1 .")
    graph.update(PREFIX + "DELETE { ?s ?p ?o } WHERE { " + where + " }")
    rows = graph.query(PREFIX + "SELECT ?s ?o { ?s :p ?o }")
    assert {f"{str(row.s)[-1]}{row.o}" for row in rows} == {"a1", "b2", "c1"}


def test_language_tags_in_another_case_are_equal():
    data = '@prefix : <http://e/> . :a :p "x"@en . :b :p "x"@nl .'
    graph = dataset(data)
    graph.update(
        PREFIX + "DELETE { ?s :p ?o } WHERE { ?s :p ?o "
        '{ BIND(COALESCE(?none, STRLANG("x", "EN")) AS ?o) } }'
    )
    assert {str(row.s)[-1] for row in graph.query(PREFIX + "SELECT ?s { ?s :p ?o }")} == {"b"}


# Updates of the kinds that a random comparison with RDFLib found.
GRAPHS = "@prefix : <http://e/> . :g1 { :a :q :c . } :g3 { :a :p 1 . }"


def changes(data, update, given):
    graph = dataset("@prefix : <http://e/> . " + data)
    before = set(graph.quads())
    bindings = {name: rdflib.URIRef("http://e/" + value) for name, value in given.items()}
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        graph.update(PREFIX + update, initBindings=bindings)
    after = set(graph.quads())
    return len(before - after), len(after - before)


@pytest.mark.parametrize("given", [{}, {"s": "a"}])
@pytest.mark.parametrize(
    "where",
    [
        "GRAPH ?g { ?s ?p ?o } { BIND(:c AS ?s) }",
        "GRAPH ?g { ?s ?p ?o } { BIND(COALESCE(?x, :c) AS ?s) }",
        "GRAPH ?g { ?s ?p ?o . ?s :q ?x } { BIND(COALESCE(?x, :c) AS ?s) }",
        "GRAPH ?g { ?s ?p ?o OPTIONAL { ?s :q ?x } } { BIND(COALESCE(?x, :c) AS ?s) }",
    ],
)
def test_a_bind_with_another_value_deletes_nothing(where, given):
    update = "DELETE { GRAPH ?g { ?s ?p ?o } } WHERE { " + where + " }"
    assert changes(GRAPHS, update, given) == (0, 0)


@pytest.mark.parametrize(
    ("data", "update"),
    [
        (
            ":g1 { :g1 :p :g1 . }",
            "DELETE { GRAPH ?g { ?s ?p ?o } } WHERE { GRAPH ?g { ?s ?p ?o } "
            "FILTER NOT EXISTS { { BIND(IF(BOUND(?g), :c, ?o) AS ?s) } } }",
        ),
        (
            ":g2 { :a :p 1 . }",
            "DELETE { GRAPH ?g { ?s ?p ?o } } WHERE { GRAPH ?g { ?s ?p ?o } "
            "FILTER NOT EXISTS { { BIND(IF(BOUND(?o), :b, ?y) AS ?g) } } }",
        ),
        (
            ":b :p :c .",
            "DELETE { ?s :p ?o } WHERE { ?s :p ?o "
            "FILTER NOT EXISTS { { BIND(IF(BOUND(?s), :g2, ?o) AS ?s) } } }",
        ),
    ],
)
def test_a_failing_bind_in_not_exists_deletes_nothing(data, update):
    assert changes(data, update, {}) == (0, 0)


@pytest.mark.parametrize(("using", "inserted"), [("USING NAMED :g1 USING NAMED :g2 ", 1), ("", 0)])
def test_only_named_graphs_leave_the_default_graph_empty(using, inserted):
    data = ":c :q :g1 . :g1 { :z :z :z } :g2 { :a :p :c . }"
    update = (
        f"INSERT {{ ?s :new ?o }} {using}WHERE {{ GRAPH ?g {{ ?s ?p ?o }} MINUS {{ :c :q ?y }} }}"
    )
    assert changes(data, update, {"s": "a"}) == (0, inserted)
