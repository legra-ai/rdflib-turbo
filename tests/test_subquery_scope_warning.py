"""The warning for queries that RDFLib answers in another way than the standard."""

import warnings

import pytest
from rdflib import Literal, URIRef, Variable
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Graph, SubqueryScopeWarning

PREFIX = "PREFIX : <urn:x:> "
DATA = (
    '@prefix : <urn:x:> . :ann :age 20 ; :name "Ann" ; :nick "A" . '
    ':bob :age 10 ; :name "Bob" ; :nick "B" .'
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
    "optional": "?p :age ?a OPTIONAL { SELECT ?n { ?p :name ?n } }",
    "optional-group": "?p :age ?a OPTIONAL { { SELECT ?n { ?p :name ?n } } ?q :nick ?k }",
    "distinct": "?p :age ?a OPTIONAL { SELECT DISTINCT ?n { ?p :name ?n } }",
    "joined": "?p :age ?a { SELECT ?n { ?p :name ?n } }",
    "values": "VALUES ?p { :ann } { SELECT ?n { ?p :name ?n } }",
    "side-by-side": "{ SELECT ?a { ?p :age ?a } } { SELECT ?p { ?a :name ?p } }",
    "count": "?p :age ?a { SELECT (COUNT(?n) AS ?c) { ?p :name ?n } }",
}


@pytest.mark.parametrize("name", TIED)
def test_a_subquery_with_an_outer_variable_that_it_hides_warns(name):
    [message] = warned(lambda: graph().query(f"{PREFIX}SELECT * {{ {TIED[name]} }}"))
    assert "can give other rows than RDFLib" in message
    hidden = "?a" if name == "side-by-side" else "?p"
    assert f"uses {hidden} but does not return it" in message
    assert f"return {hidden} from the subquery" in message
    assert ("GROUP BY" in message) == (name == "count")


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
        # SPARQL is still discussing EXISTS.
        "?p :age ?a FILTER EXISTS { SELECT ?n { ?p :name ?n } }",
        "?p :age ?a ; :name ?select",
    ],
)
def test_other_queries_do_not_warn(pattern):
    assert warned(lambda: graph().query(f"{PREFIX}SELECT * {{ {pattern} }}")) == []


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
        assert len(graph().query(query)) == 4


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
