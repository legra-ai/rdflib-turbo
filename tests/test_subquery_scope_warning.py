"""The warning for queries that RDFLib answers in another way than the standard."""

import warnings
from pathlib import Path

import pytest
from rdflib import Graph as OriginalGraph
from rdflib import Literal, URIRef, Variable
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Graph, SubqueryScopeWarning

PREFIX = "PREFIX : <urn:x:> "
DATA = (
    '@prefix : <urn:x:> . :ann :age 20 ; :name "Ann", "Anna" ; :nick "A" . '
    ':bob :age 10 ; :name "Bob" ; :nick "B" . :cy :age 5 .'
)


def warned(call):
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        call()
    found = [entry for entry in caught if entry.category is SubqueryScopeWarning]
    assert all(entry.filename == __file__ for entry in found)
    return [str(entry.message) for entry in found]


def graph():
    return Graph().parse(data=DATA, format="turtle")


# In each of these RDFLib 7.6.0 gives other rows than the standard for DATA.
TIED = {
    "latest": "?p :age ?a OPTIONAL { SELECT ?n { ?p :name ?n } ORDER BY ?n LIMIT 1 }",
    "latest-returned": "?p :age ?a OPTIONAL { SELECT ?p ?n { ?p :name ?n } ORDER BY ?n LIMIT 1 }",
    "optional": "?p :age ?a OPTIONAL { SELECT ?n { ?p :name ?n } }",
    "optional-group": "?p :age ?a OPTIONAL { { SELECT ?n { ?p :name ?n } } ?q :nick ?k }",
    "optional-outside": "?p :age ?a OPTIONAL { ?p :nick ?k } OPTIONAL { SELECT ?q { ?q :nick ?k } }",
    "distinct": "?p :age ?a OPTIONAL { SELECT DISTINCT ?n { ?p :name ?n } }",
    "joined": "?p :age ?a { SELECT ?n { ?p :name ?n } }",
    "values": "VALUES ?p { :ann } { SELECT ?n { ?p :name ?n } }",
    "side-by-side": "{ SELECT ?a { ?p :age ?a } } { SELECT ?p { ?a :name ?p } }",
    "count": "?p :age ?a { SELECT (COUNT(?n) AS ?c) { ?p :name ?n } }",
    "count-in-two": "?p :age ?a { SELECT ?n { ?p :name ?n } } "
    "{ SELECT (COUNT(?m) AS ?c) { ?p :name ?m } }",
    "nested": "?p :age ?a { SELECT ?n { { SELECT ?n { ?p :name ?n } } } }",
    "exists": "?p :age ?a { SELECT ?q { ?q :nick ?k FILTER NOT EXISTS { ?p :nick ?k } } }",
    "minus": "?p :age ?a { SELECT ?q { ?q :nick ?k MINUS { ?p :nick ?k } } }",
    "minus-returned": "?p :age ?a { SELECT ?p ?q { ?q :nick ?k MINUS { ?p :nick ?k } } }",
    "bound": "?p :age ?a { SELECT ?q { ?q :nick ?k FILTER(BOUND(?p)) } }",
    "function": "?p :age ?a { SELECT ?q { ?q :nick ?k FILTER(sameTerm(?q, ?p)) } }",
    "count-of-outer": "?p :age ?a { SELECT (COUNT(?p) AS ?c) { ?q :nick ?k } }",
}
RETURNING_HELPS = {"optional", "distinct", "joined", "values", "side-by-side", "count-in-two"}


def rows(graph_type, pattern, without=""):
    """The rows as a sorted list, without the variable that only a repair has."""
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", SubqueryScopeWarning)
        found = graph_type().parse(data=DATA, format="turtle")
        found = found.query(f"{PREFIX}SELECT * {{ {pattern} }}").bindings
    return sorted(
        sorted((str(name), value.n3()) for name, value in row.items() if str(name) != without)
        for row in found
    )


@pytest.mark.parametrize("name", TIED)
def test_a_subquery_that_rdflib_ties_warns(name):
    assert rows(OriginalGraph, TIED[name]) != rows(Graph, TIED[name])
    [message] = warned(lambda: graph().query(f"{PREFIX}SELECT * {{ {TIED[name]} }}"))
    hidden = {"optional-outside": "?k", "side-by-side": "?a"}.get(name, "?p")
    assert f"gives a subquery the outer value of {hidden}." in message
    assert (f"return {hidden} from the subquery" in message) == (name in RETURNING_HELPS)
    assert "https://github.com/legra-ai/rdflib-turbo#subqueries-that-use-outer-var" in message


# A query, and one that gives RDFLib's rows for it. The README has them too.
REPAIRS = [
    (TIED["optional"], "?p :age ?a OPTIONAL { SELECT ?p ?n { ?p :name ?n } }"),
    (
        TIED["count"],
        "?p :age ?a OPTIONAL { SELECT ?p (COUNT(?n) AS ?k) { ?p :name ?n } GROUP BY ?p } "
        "BIND(COALESCE(?k, 0) AS ?c)",
    ),
    (
        TIED["latest"],
        "?p :age ?a OPTIONAL { SELECT ?p (MIN(?v) AS ?n) { ?p :name ?v } GROUP BY ?p }",
    ),
    (
        "?p :age ?a { SELECT ?q { ?q :age ?b FILTER NOT EXISTS { ?p :name ?n } } }",
        "?p :age ?a { SELECT ?p ?a ?q { ?p :age ?a . ?q :age ?b "
        "FILTER NOT EXISTS { ?p :name ?n } } }",
    ),
    (
        "?p :age ?a { SELECT (COUNT(?p) AS ?c) { ?q :name ?n } }",
        "?p :age ?a OPTIONAL { SELECT ?p ?a (COUNT(?p) AS ?k) { ?p :age ?a . ?q :name ?n } "
        "GROUP BY ?p ?a } BIND(COALESCE(?k, 0) AS ?c)",
    ),
]


@pytest.mark.parametrize(("query", "repaired"), REPAIRS)
def test_the_repairs_of_the_readme_give_the_rows_of_rdflib(query, repaired):
    readme = Path(__file__).parents[1].joinpath("README.md").read_text(encoding="utf-8")
    assert f"| `{query}` | `{repaired}`" in readme
    assert rows(Graph, repaired, without="k") == rows(OriginalGraph, query)
    assert warned(lambda: graph().query(f"{PREFIX}SELECT * {{ {repaired} }}")) == []


def test_returning_the_variables_gives_the_rows_of_rdflib():
    for name in sorted(RETURNING_HELPS - {"side-by-side"}):
        repaired = TIED[name].replace("?n {", "?p ?n {", 1)
        assert rows(Graph, repaired) == rows(OriginalGraph, TIED[name]), name
    beside = "{ SELECT ?a { ?p :age ?a } } { SELECT ?p ?a { ?a :name ?p } }"
    assert rows(Graph, beside) == rows(OriginalGraph, TIED["side-by-side"])


def test_max_is_the_repair_for_a_descending_order():
    query = TIED["latest"].replace("BY ?n", "BY DESC(?n)")
    assert rows(Graph, REPAIRS[2][1].replace("MIN", "MAX")) == rows(OriginalGraph, query)


@pytest.mark.parametrize(
    "pattern",
    [
        "?p :age ?a OPTIONAL { SELECT ?p ?n { ?p :name ?n } }",
        "?p :age ?a OPTIONAL { SELECT * { ?p :name ?n } }",
        "?p :age ?a OPTIONAL { SELECT ?n { ?q :name ?n } }",
        "?p :age ?a { SELECT ?p (COUNT(?n) AS ?c) { ?p :name ?n } GROUP BY ?p }",
        # RDFLib follows the standard for these.
        "?p :age ?a { SELECT ?n { ?p :name ?n } ORDER BY ?n LIMIT 1 }",
        "?p :age ?a { SELECT DISTINCT ?n { ?p :name ?n } }",
        "?p :age ?a { SELECT ?q ?n { ?q :name ?n VALUES ?p { :ann } } }",
        # SPARQL is still discussing EXISTS.
        "?p :age ?a FILTER EXISTS { SELECT ?n { ?p :name ?n } }",
        "?p :age ?a ; :name ?select",
        # RDFLib doesn't give these the outer value.
        "?p :age ?a { SELECT (COUNT(?q) AS ?c) { ?q :age ?b FILTER(?b > ?a) } }",
        "?p :age ?a OPTIONAL { SELECT ?q { ?q :age ?b FILTER(?b IN (?a, 7)) } }",
        "?p :age ?a { SELECT ?q { ?q :age ?b BIND(?a + 1 AS ?next) } }",
        "?p :age ?a { SELECT ?q (?a + 1 AS ?next) { ?q :age ?b } }",
        "?p :age ?a { SELECT ?q { ?q :age ?b } ORDER BY ?a }",
        "?p :age ?a OPTIONAL { SELECT ?q { ?q :name ?n } ORDER BY ?n LIMIT 1 }",
    ],
)
def test_other_queries_do_not_warn(pattern):
    assert warned(lambda: graph().query(f"{PREFIX}SELECT * {{ {pattern} }}")) == []
    # RDFLib also has an empty row for a GROUP BY without a match.
    if "EXISTS" not in pattern and "GROUP BY" not in pattern:
        assert rows(Graph, pattern) == rows(OriginalGraph, pattern)


def test_a_given_variable_is_not_hidden():
    query = f"{PREFIX}SELECT * {{ {TIED['optional']} }}"
    for name in ("p", Variable("p")):
        given = {name: Literal(1)}
        assert warned(lambda given=given: graph().query(query, initBindings=given)) == []


def test_prepared_queries_and_updates_warn():
    prepared = prepareQuery(f"SELECT * {{ {TIED['optional']} }}", initNs={"": "urn:x:"})
    assert len(warned(lambda: graph().query(prepared))) == 1
    update = f"{PREFIX}INSERT {{ ?p :label ?n }} WHERE {{ {TIED['optional']} }}"
    assert len(warned(lambda: graph().update(update))) == 1


def test_the_warning_can_be_an_error_or_off():
    query = f"{PREFIX}SELECT * {{ {TIED['optional']} }}"
    with warnings.catch_warnings():
        warnings.simplefilter("error", SubqueryScopeWarning)
        for _ in range(2):
            with pytest.raises(SubqueryScopeWarning):
                graph().query(query)
        warnings.simplefilter("ignore", SubqueryScopeWarning)
        assert len(graph().query(query)) == 9


def test_one_line_warns_once_for_one_text():
    data, query = graph(), f"{PREFIX}SELECT * {{ {TIED['optional']} }}"
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("default")
        for _ in range(3):
            data.query(query)
    assert len(caught) == 1


def test_subqueries_side_by_side_do_not_share_what_they_hide():
    data = "<urn:s1> <urn:p> 1 . <urn:s2> <urn:q> <urn:s3> ."
    query = "SELECT * { { SELECT ?a { ?b <urn:p> ?a } } { SELECT ?b { ?a <urn:q> ?b } } }"
    with pytest.warns(SubqueryScopeWarning):
        rows = Graph().parse(data=data, format="turtle").query(query).bindings
    assert rows == [{Variable("a"): Literal(1), Variable("b"): URIRef("urn:s3")}]
