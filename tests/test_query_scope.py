"""Groups, OPTIONAL and subqueries see their own variables only (SPARQL 1.1, 18.2.1).

Every query runs without given variables, with one that it does not use, and with ?v given.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import BNode, Graph, Literal, URIRef
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Dataset as TurboDataset
from rdflib_turbo import Graph as TurboGraph
from rdflib_turbo import Store, StoreDataset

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


@pytest.mark.parametrize(
    "query",
    [
        "SELECT * { :x :q ?v . { BIND(?v AS ?z) } }",
        "SELECT * { :x :q ?v . { :x :p ?w FILTER(?w = ?v) } }",
        "SELECT * { :x :q ?v OPTIONAL { :x :p ?w FILTER(?w = ?v) } }",
        "SELECT * { :x :q ?v . { :x :q ?w OPTIONAL { :x :p ?u FILTER(?u = ?v) } } }",
        "SELECT * { VALUES ?v { 1 9 } OPTIONAL { :x :p ?v . :x :q ?w } }",
        "SELECT * { :x :q ?v . { SELECT ?w { :x :p ?w FILTER(?w > ?v) } } }",
        "SELECT * { :x :q ?v . { SELECT DISTINCT ?v { :x :p ?v } ORDER BY ?v LIMIT 2 } }",
        "SELECT ?v { :x :q ?v FILTER EXISTS { { FILTER(?v > 1) } } }",
        "SELECT ?v { :x :q ?v FILTER EXISTS { { SELECT ?w { :x :p ?w FILTER(?v > 1) } } } }",
        "SELECT ?v { :x :q ?v FILTER NOT EXISTS { { SELECT ?v { :x :p ?v } OFFSET 2 } } }",
        "SELECT * { :x :p ?v MINUS { :x :q ?v } }",
        "SELECT * { { :x :q ?v } UNION { BIND(7 AS ?w) } FILTER(?v > 1) }",
    ],
)
@pytest.mark.parametrize("bindings", [{}, {"other": Literal(1)}, {"v": Literal(2)}])
def test_a_prepared_query_gives_the_rows_of_its_text(query, bindings):
    graph = TurboGraph().parse(data=DATA, format="turtle")
    prepared = prepareQuery("PREFIX : <urn:> " + query)
    actual = sorted(map(str, graph.query(prepared, initBindings=bindings).bindings))
    text = graph.query("PREFIX : <urn:> " + query, initBindings=bindings)
    assert actual == sorted(map(str, text.bindings))


def test_an_update_uses_the_same_scope():
    graph = TurboGraph().parse(data=DATA, format="turtle")
    update = "PREFIX : <urn:> INSERT { :x :r ?z } WHERE { :x :q ?v . { BIND(?v + 1 AS ?z) } }"
    graph.update(update)
    assert not list(graph.objects(URIRef("urn:x"), URIRef("urn:r")))
    graph.update(update, initBindings={"v": Literal(2)})
    assert list(graph.objects(URIRef("urn:x"), URIRef("urn:r"))) == [Literal(3)]


OLD = "GRAPH ?g { ?s ?p ?o }"
NEW = "GRAPH ?g { ?s :new ?o }"


@pytest.mark.parametrize("on_disk", [False, True])
@pytest.mark.parametrize(
    "group", ["{{ BIND({graph} AS ?g) }}", "{{ SELECT ?g {{ BIND({graph} AS ?g) }} }}"]
)
@pytest.mark.parametrize("change", ["DELETE", "INSERT", "DELETE INSERT"])
@pytest.mark.parametrize("scope", ["", "WITH", "USING"])
def test_an_update_changes_only_the_graph_that_the_nested_group_names(
    tmp_path, scope, change, group, on_disk
):
    """Earlier versions changed every named graph (SPARQL 1.1, 18.5)."""
    new = f"DELETE {{ {OLD} }}" if "DELETE" in change else ""
    new += f" INSERT {{ {NEW} }}" if "INSERT" in change else ""
    start = "WITH :other" if scope == "WITH" else ""
    using = "USING NAMED :g1 USING NAMED :g2" if scope == "USING" else ""
    default, one, two = ("a", "p", 1), ("b", "p", 2), ("c", "p", 3)
    for graph in ("zz", "g1"):
        store = Store(tmp_path / graph) if on_disk else Store()
        dataset = TurboDataset(store=store)
        dataset.update(
            "PREFIX : <urn:> INSERT DATA { :a :p 1 GRAPH :g1 { :b :p 2 } GRAPH :g2 { :c :p 3 } }"
        )
        where = f"{{ {OLD} {group.format(graph=':' + graph)} }}"
        dataset.update(f"PREFIX : <urn:> {start} {new} {using} WHERE {where}")
        expected = {default, one, two}
        if graph == "g1":
            expected -= {one} if "DELETE" in change else set()
            expected |= {("b", "new", 2)} if "INSERT" in change else set()
        left = {
            (str(s).removeprefix("urn:"), str(p).removeprefix("urn:"), o.toPython())
            for s, p, o, _ in dataset.quads()
        }
        assert left == expected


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


def test_group_by_can_rename_a_variable():
    query = "SELECT ?t (COUNT(*) AS ?n) { ?s :q ?v } GROUP BY (?v AS ?t)"
    for graph in [Graph(), TurboGraph()]:
        graph.parse(data=DATA, format="turtle")
        assert rows(graph, query) == ["n=1 t=1", "n=1 t=2", "n=1 t=3"]


def test_a_label_gives_a_new_blank_node_in_each_row():
    graph = TurboGraph().parse(data=DATA, format="turtle")
    query = 'SELECT (BNODE("a") AS ?x) (BNODE("a") AS ?y) (BNODE("b") AS ?z) { <urn:x> <urn:q> ?v }'
    result = list(graph.query(query))
    assert all(row.x == row.y and isinstance(row.x, BNode) for row in result)
    assert len({node for row in result for node in row}) == 6


GROUPS = """@prefix : <urn:> .
:a :p 1, 2, 3, 4 ; :k 4 ; :q 7 . :b :p 1 ; :k 1 ; :q 7 . :c :p 9 ; :k 2 ; :q 2 ."""


def letters(graph, query, bindings=None):
    result = graph.query("PREFIX : <urn:> " + query, initBindings=bindings)
    return "".join(sorted(str(row.s)[-1] for row in result))


@pytest.mark.parametrize(
    "condition,expected",
    [
        ("?y > 5", "ab"),
        ("?y > 5 && COUNT(?x) > 1", "a"),
        ("COALESCE(?y, 0) = 2", "c"),
        ("BOUND(?y)", "abc"),
        ("BOUND(?z)", ""),
        ("?s = :a", "a"),
        ("?n > 1", ""),  # HAVING comes before the names of SELECT
    ],
)
def test_having_takes_a_sample_of_a_variable_that_is_no_key(condition, expected):
    # SPARQL 1.1, section 18.2.4.1, and RDFLib.
    graph = TurboGraph().parse(data=GROUPS, format="turtle")
    query = "SELECT ?s (COUNT(?x) AS ?n) { ?s :p ?x ; :q ?y } GROUP BY ?s "
    for bindings in (None, {"unused": Literal(1)}):
        assert letters(graph, f"{query} HAVING({condition})", bindings) == expected


def test_a_select_with_groups_uses_a_given_value():
    graph = TurboGraph().parse(data=GROUPS, format="turtle")
    query = "SELECT ?s ((COUNT(?x) - ?max) AS ?d) { ?s <urn:p> ?x } GROUP BY ?s"
    result = graph.query(query, initBindings={"max": Literal(1)})
    assert sorted(int(row.d) for row in result) == [0, 0, 3]
    nested = f"SELECT ?s {{ {{ {query} }} FILTER(?d > 0) }}"
    assert letters(graph, nested, {"max": Literal(1)}) == "a"


# What `?s :k ?n FILTER EXISTS { ... }` keeps when the subquery counts. RDFLib's answers.
AGGREGATES = [
    ("SELECT ?t (COUNT(?x) AS ?n) { ?t :p ?x } GROUP BY ?t HAVING(?n > 3)", "a"),
    ("SELECT ?t (COUNT(?x) AS ?n) { ?t :p ?x } GROUP BY ?t HAVING(?n > 1)", "a"),
    ("SELECT ?t (COUNT(?x) AS ?m) { ?t :p ?x } GROUP BY ?t HAVING(?n > 1)", "ac"),
    ("SELECT ?t (COUNT(?x) AS ?n) { ?t :p ?x } GROUP BY ?t HAVING(COUNT(?x) > 3)", "a"),
    ("SELECT ?t (COUNT(?x) AS ?m) { ?t :p ?x } GROUP BY ?t HAVING(SUM(?n) > 12)", "a"),
    ("SELECT (COUNT(?x) AS ?c) { ?t :p ?x } GROUP BY ?n HAVING(?n > 1)", "ac"),
    ("SELECT ?t (MAX(?x) AS ?n) { ?t :p ?x } GROUP BY ?t", "ab"),
    # The alias gets no value: ABS of an IRI is an error.
    ("SELECT ?t (ABS(MAX(?t)) AS ?n) { ?t :p ?x } GROUP BY ?t", "abc"),
    ("SELECT ?t (ABS(MAX(?t)) AS ?n) { ?t :p ?x } GROUP BY ?t HAVING(?n > 1)", "ac"),
]


@pytest.mark.parametrize("subquery,expected", AGGREGATES)
def test_an_aggregate_in_exists_with_the_name_of_an_outer_variable(subquery, expected):
    graph = TurboGraph().parse(data=GROUPS, format="turtle")
    others = "".join(letter for letter in "abc" if letter not in expected)
    for bindings in (None, {"unused": Literal(1)}):
        for word, answer in (("EXISTS", expected), ("NOT EXISTS", others)):
            query = f"SELECT ?s {{ ?s :k ?n FILTER {word} {{ {{ {subquery} }} }} }}"
            assert letters(graph, query, bindings) == answer


def test_the_class_store_gives_the_same_rows_for_such_a_subquery():
    counts = "?s :q ?x } GROUP BY ?s HAVING(?n > 1)"
    query = f"""PREFIX : <urn:> SELECT ?s ?n {{ ?s :p ?n FILTER EXISTS {{
        SELECT ?s (COUNT(?x) AS ?n) {{ {counts} }} }}"""
    data = """@prefix : <urn:> . :a :p 2, 3 ; :q 1, 2 . :b :p 5 ; :q 1, 2 .
        :c :p 2 ; :q 1, 2 . :d :p 1 ; :q 1 ."""
    with Store() as store:
        store.parse(data=data)
        rows = sorted((row.s[-1], int(row.n)) for row in store.query(query))
    assert rows == [("a", 2), ("a", 3), ("b", 5), ("c", 2)]


def test_an_update_with_exists_changes_what_the_query_finds():
    graph = TurboGraph().parse(data=GROUPS, format="turtle")
    condition = "FILTER EXISTS { { SELECT ?x { :a :p ?x FILTER(?x = ?n) } } }"
    assert letters(graph, f"SELECT ?s {{ ?s :k ?n {condition} }}") == ""
    graph.update(f"PREFIX : <urn:> DELETE {{ ?s :k ?n }} WHERE {{ ?s :k ?n {condition} }}")
    assert letters(graph, "SELECT ?s { ?s :k ?n }") == "abc"


NESTED_OPTIONAL = "<urn:r> ?y OPTIONAL { ?n <urn:r> <urn:a> OPTIONAL { ?z <urn:q> ?y } }"
NESTED_DATA = "@prefix : <urn:> . :c :q 1 ; :r :a . :b :r :c . :d :r :c ."


def test_an_optional_in_an_optional_beside_another_join():
    # The inner OPTIONAL gives ?y the value 1, so its group never joins (18.5, LeftJoin).
    graph = TurboGraph().parse(data=NESTED_DATA, format="turtle")
    query = f"SELECT ?w ?n {{ ?w {NESTED_OPTIONAL} VALUES ?y {{ <urn:c> }} }}"
    for bindings in (None, {"unused": Literal(1)}):
        found = sorted(graph.query(query, initBindings=bindings))
        assert found == [(URIRef("urn:b"), None), (URIRef("urn:d"), None)]


def test_order_by_an_aggregate_uses_a_given_value():
    graph = TurboGraph().parse(data="@prefix : <urn:> . :a :p 1, 2, 3 . :b :p 1 . :c :p 1, 2 .")
    query = "SELECT ?s { ?s <urn:p> ?v } GROUP BY ?s ORDER BY (COUNT(?v) * ?factor)"
    for factor, expected in ((1, "bca"), (-1, "acb")):
        result = graph.query(query, initBindings={"factor": Literal(factor)})
        assert "".join(str(row.s)[-1] for row in result) == expected


def test_a_row_of_values_stays_without_a_match_in_optional():
    graph = TurboGraph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")
    query = "SELECT ?s ?o { VALUES ?s { <urn:a> <urn:absent> } OPTIONAL { ?s <urn:p> ?o } }"
    rows = {(str(row.s), row.o and row.o.toPython()) for row in graph.query(query)}
    assert rows == {("urn:a", 1), ("urn:absent", None)}


# What `FILTER EXISTS { ... }` keeps of :x with ?v = 1, 2 and 3: without a given value, and
# with 3 given for ?v. The answers are RDFLib's, except where a comment says otherwise.
EXISTS = [
    # Triple patterns in a subquery see the outer row.
    ("{ SELECT ?z { :x :p ?z . ?s :q ?v } }", "123", "3"),
    ("{ SELECT ?z { ?z :p ?v } }", "123", "3"),
    ("{ SELECT ?z { ?z :p+ ?v } }", "123", "3"),
    ("{ SELECT ?z { :y :p ?z . ?z :q ?v } }", "", ""),
    ("{ SELECT (COUNT(*) AS ?n) { ?s :p ?v } HAVING(COUNT(*) = 1) }", "123", "3"),
    # Conditions in a subquery see only a given value.
    ("{ SELECT ?z { FILTER(?v > 1) } }", "", "3"),
    ("{ SELECT ?z { BIND(?v AS ?z) FILTER(BOUND(?z)) } }", "", "3"),
    ("{ SELECT ?z { { SELECT ?z { FILTER(?v > 1) } } } }", "", "3"),
    # Both.
    ("{ SELECT ?z { :x :p ?z FILTER(?z = ?v) } }", "", "3"),
    ("{ SELECT ?z { :x :p ?z OPTIONAL { :x :q ?u FILTER(?v = 1) } FILTER(BOUND(?u)) } }", "", ""),
    # SPARQL leaves these open.
    ("BIND(2 AS ?v) :x :q ?v", "2", ""),
    ("VALUES ?v { 2 } :x :q ?v", "2", ""),
    ("{ SELECT ?z { VALUES ?v { 2 } :x :p ?z } }", "2", ""),
    ("?s :q ?w MINUS { :x :p ?v }", "", ""),
    ("?s :p ?z MINUS { ?s :p ?z FILTER(?v > 0) }", "123", ""),
    ("?s :p ?z MINUS { ?t :q ?w FILTER(?v > 0) }", "123", ""),
    # RDFLib gives none without a given value: SPARQL 1.1, section 18.6, replaces the variable.
    ("{ FILTER(?v > 1) }", "23", "3"),
    ("{ SELECT ?v { FILTER(?v > 1) } }", "23", "3"),
]


@pytest.mark.parametrize("group,expected,given", EXISTS)
@pytest.mark.parametrize("not_", ["", "NOT "])
def test_what_exists_sees_of_the_outer_row(group, expected, given, not_):
    graph = TurboGraph().parse(data=DATA, format="turtle")
    query = f"SELECT ?v {{ :x :q ?v FILTER {not_}EXISTS {{ {group} }} }}"

    def found(values):
        return "".join(rows(graph, query, values)).replace("v=", "")

    if not_:
        expected = "".join(value for value in "123" if value not in expected)
        given = "" if given else "3"
    assert found(None) == found({}) == found({"other": Literal(1)}) == expected
    assert found({"v": Literal(3)}) == given


def focus_values(data, targets, select):
    shapes = (
        "@prefix sh: <http://www.w3.org/ns/shacl#> . <urn:shape> a sh:NodeShape ; "
        f"sh:targetNode {targets} ; sh:sparql [ sh:select '''{select}''' ] ."
    )
    _, report, _ = validate(
        Graph().parse(data=data, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
    )
    value = URIRef("http://www.w3.org/ns/shacl#value")
    return sorted(str(term) for term in report.objects(None, value))


@pytest.mark.parametrize(
    "subquery",
    [
        "SELECT $this ?n { ?c <urn:name> ?n }",
        "SELECT DISTINCT $this ?n { ?c <urn:name> ?n } LIMIT 1",
        "SELECT $this ?n { ?c <urn:name>+ ?n }",
        "SELECT $this (COUNT(?n) AS ?count) { ?c <urn:name> ?n } GROUP BY $this HAVING(COUNT(?n) > 0)",
    ],
)
@pytest.mark.parametrize("not_,expected", [("", "urn:a"), ("NOT ", "urn:b")])
def test_a_subquery_in_exists_of_a_shape_sees_the_outer_row(subquery, not_, expected):
    # The answers of pySHACL with RDFLib.
    data = '<urn:t> <urn:child> <urn:a>, <urn:b> . <urn:a> <urn:name> "A" .'
    select = (
        "SELECT $this ?value { $this <urn:child> ?c "
        f"FILTER {not_}EXISTS {{ {{ {subquery} }} }} BIND(?c AS ?value) }}"
    )
    assert focus_values(data, "<urn:t>", select) == [expected]


@pytest.mark.parametrize(
    "subquery,expected",
    [
        ("SELECT $this ?y { ?s <urn:q> ?y FILTER(?s = <urn:s1>) }", ""),
        ("SELECT $this ?y { ?z <urn:q> ?y FILTER(?s = <urn:s2>) }", ""),
        ("SELECT $this ?y { { ?s <urn:q> ?y } FILTER(?s = <urn:s1>) }", ""),
        ("SELECT $this ?y { ?s <urn:q> ?y BIND(?s AS ?w) FILTER(?w = <urn:s1>) }", ""),
        (
            "SELECT $this ?y { ?s <urn:q> ?y FILTER EXISTS { ?z <urn:q> 2 FILTER(?s = <urn:s1>) } }",
            "",
        ),
        (
            "SELECT $this (COUNT(?y) AS ?n) { ?z <urn:q> ?y } GROUP BY $this HAVING(?s = <urn:s2>)",
            "bc",
        ),
        (
            "SELECT $this (COUNT(?s) AS ?n) { ?z <urn:q> ?y } GROUP BY $this HAVING(COUNT(?s) = 3)",
            "abc",
        ),
        (
            "SELECT $this (COUNT(*) AS ?n) { ?s <urn:q> ?y } GROUP BY $this ?s HAVING(?s = <urn:s1>)",
            "ac",
        ),
        (
            "SELECT $this (COUNT(*) AS ?n) { ?z <urn:q> ?y } GROUP BY $this ?s HAVING(?s = <urn:s2>)",
            "bc",
        ),
    ],
)
def test_conditions_in_a_subquery_of_exists_see_what_it_returns(subquery, expected):
    # The answers of RDFLib: aggregates and group keys see the outer row, conditions don't.
    data = (
        "<urn:a> <urn:k> <urn:s1> . <urn:b> <urn:k> <urn:s2> . <urn:c> <urn:k> <urn:s1>, "
        "<urn:s2> . <urn:s1> <urn:q> 1, 5 . <urn:s3> <urn:q> 2 ."
    )
    pattern = f"{{ $this <urn:k> ?s FILTER EXISTS {{ {{ {subquery} }} }} }}"
    found = focus_values(data, "<urn:a>, <urn:b>, <urn:c>", f"SELECT $this {pattern}")
    assert found == [f"urn:{name}" for name in expected]
    # The same text as an ordinary query.
    rows = Graph().parse(data=data, format="turtle").query(f"SELECT DISTINCT $this {pattern}")
    assert sorted(str(row.this) for row in rows) == found


@pytest.mark.parametrize(
    "pattern",
    [
        "$this <urn:p>* ?value",
        "$this <urn:p>? ?value",
        "?value (<urn:p>|<urn:q>)* $this",
        "BIND($this AS ?value) FILTER EXISTS { $this <urn:p>* $this }",
    ],
)
def test_a_target_outside_the_data_reaches_itself_in_a_shape(pattern):
    # SPARQL 1.1, section 18.4: $this stands for the term. pySHACL gives the same.
    select = f"SELECT $this ?value {{ {pattern} }}"
    found = focus_values("<urn:a> <urn:p> <urn:b> .", "<urn:absent>, 9", select)
    assert found == ["9", "urn:absent"]


def test_an_optional_in_an_optional_of_a_shape_beside_another_join():
    # Without a ?value, the value of a result is its target.
    select = f"SELECT $this (?n AS ?value) {{ ?w {NESTED_OPTIONAL} $this <urn:r> ?y }}"
    assert focus_values(NESTED_DATA, "<urn:b>, <urn:d>", select) == ["urn:b", "urn:d"]


@pytest.mark.parametrize(
    "condition,expected",
    [("!BOUND(?team)", ["urn:ann"]), ("BOUND(?team)", ["urn:bob"])],
)
def test_a_nested_optional_neither_hides_nor_invents_a_violation(condition, expected):
    # The answers of pySHACL with RDFLib. Up to 0.2.55: no violation, and both persons.
    data = (
        "<urn:ann> <urn:worksAt> <urn:north> . <urn:bob> <urn:worksAt> <urn:south> . "
        "<urn:north> a <urn:Office> . <urn:south> a <urn:Office> . "
        "<urn:sales> a <urn:Team> ; <urn:partOf> <urn:south> ."
    )
    select = (
        "SELECT $this ($this AS ?value) { ?office a <urn:Office> OPTIONAL { ?team a <urn:Team> "
        "OPTIONAL { ?team <urn:partOf> ?office } } $this <urn:worksAt> ?office "
        f"FILTER ({condition}) }}"
    )
    assert focus_values(data, "<urn:ann>, <urn:bob>", select) == expected
