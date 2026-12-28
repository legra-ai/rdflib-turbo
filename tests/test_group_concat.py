"""GROUP_CONCAT joins the text of every value, as RDFLib 7.6.0 on its own does.

Two cases differ. For an expression error RDFLib joins the message of its own exception,
"divide by 0". For DISTINCT with an unbound value it raises that exception.
"""

import pytest
from rdflib_turbo import Graph, Literal

PREFIX = "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> "


def rows(query):
    return [row[0] for row in Graph().query(PREFIX + query)]


@pytest.mark.parametrize(
    ("argument", "values", "expected"),
    [
        ("?x", '"a" "b"', "a b"),
        ("?x", '"a" 1 1.50 2.5e0 true', "a 1 1.50 2.5 true"),
        ("?x", '"01"^^xsd:integer "1"^^xsd:boolean "PT36H"^^xsd:dayTimeDuration', "01 1 PT36H"),
        ("?x", '"2020-01-01"^^xsd:date "x"^^<urn:t> "x"^^xsd:integer', "2020-01-01 x x"),
        ("?x", "99999999999999999999", "99999999999999999999"),
        ("?x", '<urn:a> "b"', "urn:a b"),
        ("?x", '"a"@en "b"@en', "a b"),
        ("?x", '"a"@en "b"@nl "c"', "a b c"),
        ("?x", '"" 1 ""', " 1 "),
        ("?x", '1 UNDEF "b"', "1 b"),
        ("?x", 'UNDEF "b"', "b"),
        ("?x", "UNDEF UNDEF", ""),
        ("STR(?x)", "1 UNDEF 2", "1 2"),
        ("?x + 1", "1 2", "2 3"),
        ('?x; SEPARATOR=", "', '1 "b" 3', "1, b, 3"),
        ('?x; SEPARATOR=""', '1 "b"', "1b"),
        ("DISTINCT ?x", '1 1 "a" "a" "a"@en "01"^^xsd:integer "1"', "1 a a 01 1"),
        ('DISTINCT ?x; SEPARATOR="|"', "1 UNDEF 1 2", "1|2"),
    ],
)
def test_texts(argument, values, expected):
    if "2.5e0" in values and rows("SELECT (STR(2.5e0) AS ?v) {}") == [Literal("2.5e0")]:
        expected = expected.replace("2.5", "2.5e0")  # The text as written.
    found = rows(f"SELECT (GROUP_CONCAT({argument}) AS ?v) {{ VALUES ?x {{ {values} }} }}")
    assert found == [Literal(expected)]


def test_no_solutions():
    assert rows("SELECT (GROUP_CONCAT(?x) AS ?v) { ?s ?p ?x }") == [Literal("")]
    assert rows("SELECT (GROUP_CONCAT(?x) AS ?v) { ?s ?p ?x } GROUP BY ?s") == []


def test_an_optional_value_that_is_missing():
    graph = Graph()
    graph.parse(data="@prefix : <urn:> . :a :n 1, 2 . :b :m 3 .", format="turtle")
    query = """SELECT ?s (GROUP_CONCAT(?n) AS ?v)
               { ?s ?p ?o OPTIONAL { ?s <urn:n> ?n } } GROUP BY ?s ORDER BY ?s"""
    found = [str(row[1]) for row in graph.query(query)]
    assert sorted(found[0].split()) == ["1", "1", "2", "2"]
    assert found[1] == ""


def test_a_blank_node_gives_its_label():
    query = "SELECT ?x (GROUP_CONCAT(?x) AS ?v) { BIND(BNODE() AS ?x) } GROUP BY ?x"
    ((node, text),) = Graph().query(query)
    assert str(text) == str(node)


def test_an_expression_error_gives_no_text():
    query = "SELECT ?k (GROUP_CONCAT(1 / ?x) AS ?v) { VALUES (?k ?x) { (1 0) (1 1) } } GROUP BY ?k"
    ((key, text),) = Graph().query(query)
    assert (str(key), text) == ("1", None)


def test_a_missing_value_in_an_expression_is_left_out():
    query = "SELECT (GROUP_CONCAT(?x + 1) AS ?v) { VALUES ?x { 1 UNDEF 3 } }"
    assert rows(query) == [Literal("2 4")]
