"""A nested group that gives `?g` a value keeps only the rows with that value (SPARQL 1.1, 18.5).

`BIND` and a subquery can give a variable another value than the rows around them have. Such
rows do not join. Earlier versions kept them, so an update changed every named graph.
"""

import pytest
import rdflib.graph
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Store

OLD = "GRAPH ?g { ?s ?p ?o }"
NEW = "GRAPH ?g { ?s :new ?o }"
E = "urn:"
# NAME stands for the graph that the group names.
BOUND = "{ BIND(NAME AS ?g) }"
SELECTED = "{ SELECT ?g { BIND(NAME AS ?g) } }"
GIVEN = [
    None,
    {"unused": Literal(1)},
    {"g": URIRef("urn:g1")},
    {"g": URIRef("urn:g2")},
    {"s": URIRef("urn:b")},
]


def filled(dataset):
    # RDFLib cannot insert into the default graph of a dataset with an update.
    for graph, s, o in ((None, "a", 1), ("g1", "b", 2), ("g2", "c", 3)):
        view = dataset.graph(URIRef(E + graph)) if graph else dataset.default_context
        view.add((URIRef(E + s), URIRef(E + "p"), Literal(o)))
    return dataset


def statements(dataset):
    return {
        (str(s).removeprefix("urn:"), str(p).removeprefix("urn:"), o.toPython())
        for s, p, o, _ in dataset.quads()
    }


def rows(dataset, query, given=None):
    result = dataset.query(query, initBindings=given)
    return sorted(
        " ".join(
            sorted(f"{name}={value}".replace("urn:", "") for name, value in row.asdict().items())
        )
        for row in result
    )


@pytest.mark.parametrize("on_disk", [False, True])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
@pytest.mark.parametrize("change", ["DELETE", "INSERT", "DELETE INSERT"])
@pytest.mark.parametrize("scope", ["", "WITH", "USING"])
def test_an_update_changes_only_the_graph_that_the_nested_group_names(
    tmp_path, scope, change, group, on_disk
):
    new = f"DELETE {{ {OLD} }}" if "DELETE" in change else ""
    new += f" INSERT {{ {NEW} }}" if "INSERT" in change else ""
    start = "WITH :other" if scope == "WITH" else ""
    using = "USING NAMED :g1 USING NAMED :g2" if scope == "USING" else ""
    default, one, two = ("a", "p", 1), ("b", "p", 2), ("c", "p", 3)
    for graph in ("zz", "g1"):
        dataset = filled(Dataset(store=Store(tmp_path / graph) if on_disk else Store()))
        where = f"{{ {OLD} {group.replace('NAME', ':' + graph)} }}"
        dataset.update(f"PREFIX : <urn:> {start} {new} {using} WHERE {where}")
        expected = {default, one, two}
        if graph == "g1":
            expected -= {one} if "DELETE" in change else set()
            expected |= {("b", "new", 2)} if "INSERT" in change else set()
        assert statements(dataset) == expected


@pytest.mark.parametrize("given", GIVEN)
@pytest.mark.parametrize(
    "where",
    [
        f"{OLD} {BOUND}",
        f"{OLD} {SELECTED}",
        OLD + " { BIND(NAME AS ?g) BIND(1 AS ?k) }",
        OLD + " { { BIND(NAME AS ?g) } UNION { BIND(:g2 AS ?g) } }",
        OLD + " FILTER EXISTS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " FILTER NOT EXISTS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " MINUS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " OPTIONAL { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        f"{BOUND} {OLD}",
    ],
)
def test_an_update_leaves_what_rdflib_leaves(where, given):
    for graph in (":g1", ":zz"):
        pattern = where.replace("NAME", graph)
        update = f"PREFIX : <urn:> DELETE {{ {OLD} }} WHERE {{ {pattern} }}"
        dataset, reference = filled(Dataset()), filled(rdflib.graph.Dataset())
        dataset.update(update, initBindings=given)
        if given and "MINUS" in pattern:
            # With initial values MINUS follows RDFLib's queries, not its updates.
            for row in reference.query(
                f"PREFIX : <urn:> SELECT * {{ {pattern} }}", initBindings=given
            ):
                reference.graph(row.g).remove((row.s, row.p, row.o))
        else:
            reference.update(update, initBindings=given)
        assert statements(dataset) == statements(reference), update


@pytest.mark.parametrize("given", [None, {"unused": Literal(1)}, {"s": URIRef("urn:b")}])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
def test_a_query_finds_the_rows_that_the_update_changes(group, given):
    # RDFLib's update does the same. Its query keeps the rows of every graph.
    dataset = filled(Dataset())
    where = f"SELECT ?g ?s {{ {OLD} {group} }}"
    assert rows(dataset, where.replace("NAME", "<urn:g1>"), given) == ["g=g1 s=b"]
    assert rows(dataset, where.replace("NAME", "<urn:zz>"), given) == []


@pytest.mark.parametrize("given", [{"g": URIRef("urn:g1")}, {"g": URIRef("urn:g2")}])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
def test_a_query_with_a_given_value_that_bind_contradicts_answers_as_rdflib(group, given):
    # The standard has no initial values. An update changes nothing here, also as in RDFLib.
    for graph in ("<urn:g1>", "<urn:zz>"):
        query = f"SELECT ?g ?s {{ {OLD} {group.replace('NAME', graph)} }}"
        found = rows(filled(Dataset()), query, given)
        assert found == rows(filled(rdflib.graph.Dataset()), query, given)
        assert len(found) == 1


def test_an_update_compares_a_given_value_that_only_bind_uses():
    given = {"x": URIRef("urn:one")}
    for empty in (Dataset, rdflib.graph.Dataset):
        dataset = filled(empty())
        update = "INSERT { ?s ?p ?x } WHERE { { ?s ?p ?o } { BIND(<urn:two> AS ?x) } }"
        dataset.update(update, initBindings=given)
        assert statements(dataset) == {("a", "p", 1), ("b", "p", 2), ("c", "p", 3)}
        query = "SELECT ?s ?x { { ?s ?p ?o } { BIND(<urn:two> AS ?x) } }"
        assert rows(dataset, query, given) == ["s=a x=one"]


def test_a_missing_value_is_filled_in_and_terms_are_compared_exactly():
    dataset = Dataset()
    dataset.update('PREFIX : <urn:> INSERT DATA { :a :p 1 . :b :p "01"^^<urn:t> . :c :q 1 }')
    assert rows(
        dataset, "SELECT * { ?s <urn:p>|<urn:q> ?o OPTIONAL { ?s <urn:q> ?n } { BIND(1 AS ?n) } }"
    ) == [
        "n=1 o=01 s=b",
        "n=1 o=1 s=a",
        "n=1 o=1 s=c",
    ]
    assert rows(dataset, "SELECT * { ?s <urn:p> ?x { BIND(<urn:zz> AS ?s) } }") == []
    text = '"01"^^<http://www.w3.org/2001/XMLSchema#integer>'
    assert rows(dataset, f"SELECT * {{ ?s <urn:q> ?n {{ BIND({text} AS ?n) }} }}") == []


def test_an_error_after_such_a_row_is_raised():
    dataset = filled(Dataset())
    with pytest.raises(Exception, match=r"(?i)service"):
        rows(
            dataset,
            f"SELECT * {{ {OLD} {{ BIND(<urn:zz> AS ?g) SERVICE <urn:no> {{ ?x ?y ?z }} }} }}",
        )


# Around the group under test. In "minus", "optional" and "zero" a row that the group loses makes
# the update change more, not less.
AROUND = {
    "plain": "?y :p ?x {group}",
    "minus": "?y :p ?x MINUS {{ ?y :p ?x {group} }}",
    "optional": "?y :p ?x OPTIONAL {{ ?y :p ?x {group} BIND(1 AS ?hit) }} FILTER(!BOUND(?hit))",
    "count": "?y :p ?x {{ SELECT ?y (COUNT(?x) AS ?n) {{ ?y :p ?x {group} }} GROUP BY ?y }}",
    "zero": "?y :p ?x {{ SELECT (COUNT(*) AS ?n) {{ ?y :p ?x {group} }} }} FILTER(?n = 0)",
}
# The statements `?y :p ?x` that each form changes, in the order of AROUND. These are the answers of
# SPARQL 1.1, and with ?given those of RDFLib. Inside MINUS that is the answer of its queries.
CERTAIN = {
    "{ BIND(:b AS ?x) }": ("ab", "bc cc", "bc cc", "ab", ""),
    "{ ?y :q ?w BIND(?y AS ?x) }": ("cc", "ab bc", "ab bc", "cc", ""),
    "{ SELECT ?x { ?own :q ?w BIND(?own AS ?x) } }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ ?y :q ?w BIND(:b AS ?x) FILTER(BOUND(?y)) }": ("ab", "bc cc", "bc cc", "ab", ""),
    "{ ?y :q ?w BIND(:b AS ?x) FILTER EXISTS { ?y :q ?z } }": ("ab", "bc cc", "bc cc", "ab", ""),
    "{ { ?y :q ?w } UNION { ?y :p ?w } BIND(?y AS ?x) }": ("cc", "ab bc", "ab bc", "cc", ""),
    "{ VALUES ?y { :b :a } BIND(?y AS ?x) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ GRAPH ?y { ?u :q ?w } BIND(?y AS ?x) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ BIND(?given AS ?x) }": ("ab", "", "bc cc", "ab", ""),
    "{ SELECT ?x { BIND(?given AS ?x) } }": ("ab", "", "bc cc", "ab", ""),
    "{ BIND(IRI(STR(?given)) AS ?x) }": ("ab", "", "bc cc", "ab", ""),
}
# These groups use a variable that has no certain value there, only outside. The join does not
# compare the values then. Alone and in a count an update leaves out the rows that do not fit the
# group on its own, as SPARQL 1.1 says. In MINUS and OPTIONAL they change what they always changed.
# That is not always right, but comparing would make an update delete too much inside MINUS.
FROM_OUTSIDE = {
    "{ BIND(?y AS ?x) }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ BIND(COALESCE(?y, :zz) AS ?x) }": ("", "", "", "", "ab bc cc"),
    "{ BIND(?y AS ?x) ?y :q ?w }": ("ab bc cc", "", "ab bc", "ab bc cc", ""),
    "{ { BIND(?y AS ?x) } { ?y :q ?w } }": ("ab bc cc", "", "ab bc", "ab bc cc", ""),
    "{ SELECT ?x { ?y :q ?w BIND(?y AS ?x) } }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ BIND(:b AS ?x) FILTER(!BOUND(?y)) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ BIND(:b AS ?x) FILTER EXISTS { ?y :q ?z } }": ("ab", "", "", "ab", ""),
    "{ BIND(:b AS ?x) FILTER NOT EXISTS { ?y :q ?z } }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ BIND(IF(EXISTS { ?y :q ?z }, :b, :c) AS ?x) }": ("ab", "", "", "ab", ""),
    "{ OPTIONAL { ?y :q ?w } BIND(?y AS ?x) }": ("cc", "", "", "cc", ""),
    "{ { ?y :q ?w } UNION { ?v :q ?w } BIND(?y AS ?x) }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ VALUES ?y { UNDEF :a } BIND(?y AS ?x) }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ ?s :q ?o { BIND(?y AS ?x) } }": ("ab bc cc", "", "", "ab bc cc", ""),
    "{ GRAPH ?y { ?u :q ?w BIND(?y AS ?x) } }": ("ab bc", "cc", "cc", "ab bc", ""),
}
# MINUS in the group. Its sides surely share a variable with a value, so the answers are those of
# SPARQL 1.1.
MINUS_CERTAIN = {
    "{ ?y :q ?w MINUS { ?y :p :c } BIND(:b AS ?x) }": ("ab", "bc cc", "bc cc", "ab", ""),
    "{ ?y :q ?w OPTIONAL { ?y :p ?z MINUS { ?y :p :c } } BIND(:b AS ?x) }": (
        "ab",
        "bc cc",
        "bc cc",
        "ab",
        "",
    ),
    "{ { ?y :q :b MINUS { ?y :p :c } } UNION { ?y :q :a } BIND(:b AS ?x) }": (
        "ab",
        "bc cc",
        "bc cc",
        "ab",
        "",
    ),
    "{ SELECT ?x { ?own :q ?w MINUS { ?own :p :c } BIND(:b AS ?x) } }": (
        "ab",
        "bc cc",
        "bc cc",
        "ab",
        "",
    ),
    "{ ?y :q ?w MINUS { ?y :p :b } MINUS { ?y :k ?z } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ ?y :q ?w MINUS { ?y :p ?u MINUS { ?y :q :b } } BIND(:b AS ?x) }": (
        "ab",
        "bc cc",
        "bc cc",
        "ab",
        "",
    ),
}
# The sides of this MINUS may share nothing, or only a variable of the outer row. Both sides see the
# outer row, so MINUS removes rows that it should keep. These groups change what they always changed, except
# where an update leaves out rows that do not fit the group on its own. It does not do so in a count.
MINUS_FROM_OUTSIDE = {
    "{ ?y :q ?w MINUS { ?v :p :c } BIND(:b AS ?x) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ ?v :q ?w MINUS { ?y :p :c } BIND(:b AS ?x) }": ("ab", "bc cc", "bc cc", "ab", ""),
    "{ ?v :q ?w OPTIONAL { ?v :p ?y FILTER(?y = :b) } MINUS { ?y :q ?z } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ ?y :q ?w MINUS { VALUES (?y ?z) { (UNDEF :a) (:c :a) } } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ ?v :q ?w OPTIONAL { ?v :p ?y FILTER(?y = :b) } MINUS { VALUES (?y ?z) { (UNDEF :a) (:b :a) } } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ ?v :q ?w MINUS { ?z :p :c } BIND(:b AS ?x) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ ?v :q ?w MINUS { ?x :q ?z } BIND(:b AS ?x) }": ("", "ab bc cc", "ab bc cc", "", "ab bc cc"),
    "{ ?v :q ?w OPTIONAL { ?v :p ?z MINUS { ?y :p :c } } BIND(:b AS ?x) }": (
        "ab",
        "",
        "",
        "ab bc cc",
        "",
    ),
    "{ { ?v :q :b MINUS { ?y :p ?z } } UNION { ?v :k :a } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ SELECT ?x { ?own :q ?w MINUS { ?y :p ?z } BIND(:b AS ?x) } }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
    "{ ?v :q ?w MINUS { ?v :p :b } MINUS { ?y :p ?z } BIND(:b AS ?x) }": (
        "",
        "ab bc cc",
        "ab bc cc",
        "",
        "ab bc cc",
    ),
}
CHANGES = {**CERTAIN, **FROM_OUTSIDE, **MINUS_CERTAIN, **MINUS_FROM_OUTSIDE}


def chain(dataset):
    default = dataset.default_graph
    for s, p, o in ("apb", "bpc", "cpc", "aqb", "bqb", "cqa"):
        default.add((URIRef(E + s), URIRef(E + p), URIRef(E + o)))
    for name in "ab":
        dataset.graph(URIRef(E + name)).add((URIRef(E + "u"), URIRef(E + "q"), URIRef(E + "w")))
    return dataset


def changed(empty, change, where, given):
    """The statements that an update deletes or inserts, as the last letters of ?y and ?x."""
    dataset = chain(empty)
    before = {row[:3] for row in dataset.quads()}
    dataset.update(f"PREFIX : <urn:> {change} WHERE {{ {where} }}", initBindings=given)
    after = {row[:3] for row in dataset.quads()}
    return " ".join(sorted(f"{s[-1]}{o[-1]}" for s, _, o in before ^ after))


@pytest.mark.parametrize("on_disk", [False, True])
@pytest.mark.parametrize("change", ["DELETE { ?y :p ?x }", "INSERT { ?y :new ?x }"])
@pytest.mark.parametrize("around", range(len(AROUND)))
@pytest.mark.parametrize("group", CHANGES)
def test_a_nested_group_inside_a_negation(tmp_path, group, around, change, on_disk):
    where = list(AROUND.values())[around].format(group=group)
    given = {"given": URIRef("urn:b")} if "?given" in group else {}
    dataset = Dataset(store=Store(tmp_path) if on_disk else Store())
    expected = CHANGES[group][around]
    assert changed(dataset, change, where, given) == expected


@pytest.mark.parametrize("change", ["DELETE { ?y :p ?x }", "INSERT { ?y :new ?x }"])
@pytest.mark.parametrize("name", ["x", "y"])
@pytest.mark.parametrize("around", ["plain", "minus", "zero"])
@pytest.mark.parametrize("group", CERTAIN)
def test_a_nested_group_with_an_initial_value_for_the_outer_row(group, around, name, change):
    where = AROUND[around].format(group=group)
    given = {name: URIRef("urn:b"), "given": URIRef("urn:b")}
    if around == "minus":
        # With initial values MINUS follows RDFLib's queries, not its updates.
        query = f"PREFIX : <urn:> SELECT * {{ {where} }}"
        rows = chain(rdflib.graph.Dataset()).query(query, initBindings=given)
        expected = " ".join(sorted({f"{row.y[-1]}{row.x[-1]}" for row in rows}))
    else:
        expected = changed(rdflib.graph.Dataset(), change, where, given)
    assert changed(Dataset(), change, where, given) == expected


@pytest.mark.parametrize("group", ["{ ?y :q ?w BIND(?y AS ?z) }", "{ BIND(:b AS ?z) }"])
def test_a_group_in_optional_that_contradicts_an_initial_value(group):
    # RDFLib forgets ?y inside OPTIONAL, so its first BIND gives no value and contradicts nothing.
    where = AROUND["optional"].format(group=group)
    given = {"z": URIRef("urn:g1")}
    expected = changed(rdflib.graph.Dataset(), "DELETE { ?y :p ?x }", where, given)
    assert expected == ("ab bc cc" if ":b" in group else "")
    assert changed(Dataset(), "DELETE { ?y :p ?x }", where, given) == expected


MINUS_OF_A_COUNT = "{ GRAPH ?g { ?y :p ?w BIND(:g2 AS ?g) } MINUS { ?x :q ?z } }"
SEES_THE_OUTER_ROW = pytest.mark.xfail(
    strict=True,
    raises=AssertionError,
    reason=(
        "In a counted group, MINUS sees the ?x of the row outside its group and removes the one "
        "right row, so the count is 0 and the update adds statements it should not. Earlier "
        "versions have the same fault, but it was hidden: they also counted a wrong row of the "
        "other graph. Remove this mark when MINUS no longer sees the outer row."
    ),
)


@pytest.mark.parametrize("count, added", [(0, 0), (1, 2)])
@pytest.mark.parametrize(
    "counted",
    [
        pytest.param(f"GRAPH ?g {{ ?y :p ?x }} {MINUS_OF_A_COUNT}", marks=SEES_THE_OUTER_ROW),
        f"{MINUS_OF_A_COUNT} GRAPH ?g {{ ?y :p ?x }}",
    ],
    ids=["the group last", "the group first"],
)
def test_a_minus_in_the_group_that_sees_a_variable_of_the_outer_row(counted, count, added):
    # ?x has no value inside the group, so MINUS removes nothing and one row is right.
    where = f"GRAPH ?g {{ ?y :p ?x }} {{ SELECT (COUNT(*) AS ?n) {{ {counted} }} }}"
    update = f"INSERT {{ ?y :new ?x }} WHERE {{ {where} FILTER(?n = {count}) }}"
    found = []
    for dataset in (rdflib.graph.Dataset(), Dataset()):
        dataset.default_graph.add((URIRef(E + "a"), URIRef(E + "q"), URIRef(E + "b")))
        for name, value in (("g1", "c"), ("g2", "a")):
            graph = dataset.graph(URIRef(E + name))
            graph.add((URIRef(E + "c"), URIRef(E + "p"), URIRef(E + value)))
        dataset.update(f"PREFIX : <urn:> {update}")
        found.append(len(list(dataset.quads())) - 3)
    if found[0] != added:
        pytest.fail(f"RDFLib added {found[0]}")
    assert found[1] == added


# The nested group gives ?x another value than the row two levels further out. SPARQL joins those
# rows only later, and by then MINUS has used the match or OPTIONAL has kept its row.
VALUE_FROM_FURTHER_OUT = [
    "?y :p ?x OPTIONAL { ?w :p ?v MINUS { ?w :p ?v { BIND(:a AS ?x) } } }",
    "?y :p ?x OPTIONAL { ?w :p ?v MINUS { ?w :p ?v { SELECT ?x { BIND(:a AS ?x) } } } }",
    """?y :p ?x OPTIONAL { ?w :p ?v MINUS {
        ?w :p ?u OPTIONAL { ?w :p ?u { BIND(:a AS ?x) } BIND(1 AS ?hit) } FILTER(!BOUND(?hit)) } }""",
    "?y :p ?x OPTIONAL { ?w :p ?v MINUS { ?w :p ?u MINUS { ?w :p ?u { BIND(:a AS ?x) } } } }",
    # MINUS shares ?w here, so it needs the rows with the nested value, whatever the outer row has.
    "?y :p ?x OPTIONAL { ?w :p ?v MINUS { ?x :p ?w { BIND(:c AS ?x) } } }",
    "?y :p ?x OPTIONAL { ?w :p ?v MINUS { ?x :p ?w { SELECT ?x { BIND(:c AS ?x) } } } }",
    "?y :p ?x OPTIONAL { { ?w :q ?v } UNION { ?w :p ?v MINUS { ?x :p ?w { BIND(:c AS ?x) } } } }",
    # No variable is shared, so by the standard this MINUS removes nothing.
    "?y :p ?x MINUS { ?w :p ?v MINUS { ?w :p ?v { BIND(:a AS ?w) } } }",
    "?y :p ?x MINUS { ?w :p ?v OPTIONAL { ?w :p ?v { BIND(:a AS ?w) } BIND(1 AS ?hit) } }",
    # With an initial value RDFLib's MINUS always shares a variable, so this one removes all rows.
    "?y :p ?x . ?w :p ?v . MINUS { OPTIONAL { BIND(?x AS ?k) } }",
]


@pytest.mark.parametrize("unused", [None, {"unused": URIRef("http://e/b")}])
@pytest.mark.parametrize("pattern", VALUE_FROM_FURTHER_OUT)
def test_a_value_from_two_levels_further_out_is_not_compared(pattern, unused):
    ours, reference = Dataset(), rdflib.graph.Dataset()
    for data in (ours, reference):
        data.parse(data="@prefix : <http://e/> . :b :p :c . :c :p :d .", format="trig")
    query = f"PREFIX : <http://e/> SELECT ?y ?x ?w ?v {{ {pattern} }}"
    rows, expected = (list(data.query(query, initBindings=unused)) for data in (ours, reference))
    assert sorted(map(str, rows)) == sorted(map(str, expected))

    # RDFLib's update finds other rows than its query. SPARQL 1.1 agrees with the query.
    before = {(s, o) for s, _, o, _ in ours.quads()}
    for template, columns in (("?w :p ?v", slice(2, 4)), ("?y :p ?x", slice(0, 2))):
        copy = Dataset()
        copy += ours
        update = f"PREFIX : <http://e/> DELETE {{ {template} }} WHERE {{ {pattern} }}"
        copy.update(update, initBindings=unused)
        deleted = before - {(s, o) for s, _, o, _ in copy.quads()}
        assert deleted == {tuple(row)[columns] for row in expected} - {(None, None)}, update


@pytest.mark.parametrize(
    ("data", "pattern"),
    [
        (
            ":c :p :a . :b :q :b . :b :p :b . :b :q :c",
            "?y :p ?v MINUS { ?w :q ?v MINUS { ?y :p ?y { SELECT ?y { BIND(:a AS ?y) } } } }",
        ),
        (
            ":b :p :b . :c :q :c . :a :q :b",
            """{ ?y :q ?y } UNION
               { ?v :p ?w MINUS { ?y :q ?w { SELECT ?y { BIND(:a AS ?y) } } } }""",
        ),
    ],
)
def test_minus_in_a_count_that_sees_the_outer_row_deletes_nothing_more(data, pattern):
    ours, reference = Dataset(), rdflib.graph.Dataset()
    where = f"?y :p ?x OPTIONAL {{ {{ SELECT (COUNT(*) AS ?n) {{ {pattern} }} }} }} FILTER(?n = 0)"
    for dataset in (ours, reference):
        dataset.parse(data=f"@prefix : <http://e/> . {data} .", format="trig")
    assert not list(reference.query(f"PREFIX : <http://e/> SELECT * {{ {where} }}"))
    before = len(ours)
    ours.update(f"PREFIX : <http://e/> DELETE {{ ?y :p ?x }} WHERE {{ {where} }}")
    assert len(ours) == before


@pytest.mark.parametrize(
    "group",
    [
        '{ BIND("x"@EN-gb AS ?x) }',
        '{ SELECT ?x { BIND("x"@EN-gb AS ?x) } }',
        "{ ?z :q ?x BIND(1 AS ?k) }",
        "{ ?z :q ?w BIND(?w AS ?x) }",
    ],
)
def test_a_nested_group_joins_texts_whose_language_tag_has_another_case(group):
    where = f"?y :p ?x {group}"
    ours, reference = Dataset(), rdflib.graph.Dataset()
    for dataset in (ours, reference):
        data = '@prefix : <http://e/> . :a :p "x"@en-GB . :b :p "y"@en-GB . :c :q "x"@en-gb .'
        dataset.parse(data=data, format="trig")
    found, expected = (
        [
            (str(row.x), row.x.language)
            for row in dataset.query(f"PREFIX : <http://e/> SELECT ?x {{ {where} }}")
        ]
        for dataset in (ours, reference)
    )
    assert found == [("x", "en-GB")]
    # RDFLib's queries don't compare the two values of ?x, so "y" can stay there.
    assert [row for row in expected if row[0] == "x"] == found
    ours.update(f"PREFIX : <http://e/> DELETE {{ ?y :p ?x }} WHERE {{ {where} }}")
    left = {(str(s), str(o)) for s, _, o, _ in ours.quads()}
    assert left == {("http://e/b", "y"), ("http://e/c", "x")}
