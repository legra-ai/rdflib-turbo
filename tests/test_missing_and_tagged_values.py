"""Missing values in aggregates, tagged texts as conditions, IN () and comparisons.

Every expected value is that of RDFLib 7.6.0 on its own, except for DISTINCT with a missing
value and for SUM over an error or a text: RDFLib raises an exception there.
"""

import pytest
from rdflib_turbo import Graph

XSD = "http://www.w3.org/2001/XMLSchema#"
PREFIX = f"PREFIX xsd: <{XSD}> "


def value(query):
    rows = list(Graph().query(PREFIX + query))
    return str(rows[0][0]) if rows and rows[0][0] is not None else None


@pytest.mark.parametrize("distinct", ["", "DISTINCT "])
@pytest.mark.parametrize(
    ("function", "argument", "values", "expected"),
    [
        ("SUM", "?x", "1 UNDEF 3", "4"),
        ("SUM", "?x", "UNDEF 1.5", "1.5"),
        ("SUM", "?x", "UNDEF UNDEF", "0"),
        ("SUM", "?x + 1", "1 UNDEF 3", "6"),
        ("AVG", "?x", "1 UNDEF 3", "2"),
        ("AVG", "?x", "UNDEF", "0"),
        ("AVG", "?x + 1", "UNDEF 1 3", "3"),
        ("MIN", "?x", "3 UNDEF 1", "1"),
        ("MAX", "?x", "UNDEF 1 3", "3"),
        ("MAX", "?x", "UNDEF", None),
        ("MIN", "?x + 1", "1 UNDEF 3", None),
        ("COUNT", "?x", "1 UNDEF 3", "2"),
        # An error is no missing value.
        ("SUM", "?x", '1 "a"', None),
        ("SUM", "6 / ?x", "1 0", None),
        ("MIN", "6 / ?x", "1 0", None),
    ],
)
def test_aggregates_leave_out_missing_values(distinct, function, argument, values, expected):
    query = f"SELECT ({function}({distinct}{argument}) AS ?v) {{ VALUES ?x {{ {values} }} }}"
    assert value(query) == expected


def test_the_average_of_a_text_is_no_value():
    """The W3C test agg-err-01. RDFLib leaves the text out and fails that test."""
    assert value('SELECT (AVG(?x) AS ?v) { VALUES ?x { 1 "a" 3 } }') is None
    assert value("SELECT (AVG(?x) AS ?v) { VALUES ?x { 1 <urn:a> 3 } }") is None


def test_the_sum_of_an_optional_property():
    data = "@prefix : <urn:> . :a a :T ; :n 1 . :b a :T ; :n 2 . :c a :T ."
    graph = Graph().parse(data=data, format="turtle")
    query = "SELECT (SUM(?n) AS ?v) { ?s a <urn:T> OPTIONAL { ?s <urn:n> ?n } }"
    assert [str(row[0]) for row in graph.query(query)] == ["3"]


@pytest.mark.parametrize(
    ("expression", "expected"),
    [
        ('IF("a"@en, 1, 2)', "1"),
        ('IF(""@en, 1, 2)', "2"),
        ('!"a"@en', "false"),
        ('!""@en', "true"),
        ('"a"@en && true', "true"),
        ('""@en || false', "false"),
        ("<urn:a> IN ()", "false"),
        ("<urn:a> NOT IN ()", "true"),
        ("BNODE() IN ()", "false"),
        ('"2020-01-01"^^xsd:date IN ()', "false"),
        ('"a"@en IN ()', "false"),
        ("1 IN ()", "false"),
        ("?unbound IN ()", None),
        ("<urn:a> <= <urn:a>", None),
        ("<urn:a> >= <urn:a>", None),
        ("<urn:a> < <urn:a>", None),
        ('"a"^^<urn:t> <= "a"^^<urn:t>', None),
        ('"a"^^xsd:token >= "a"^^xsd:token', None),
        ('"a"^^xsd:integer <= "a"^^xsd:integer', "true"),
        ("<urn:a> = <urn:a>", "true"),
        ('"a"^^<urn:t> = "a"^^<urn:t>', "true"),
        ('"a"@en <= "a"@en', "true"),
        ("1 <= 1", "true"),
        ('SUBSTR("abc", 99999999999999999999)', ""),
        ('SUBSTR("abc", 2, 99999999999999999999)', "bc"),
        ('SUBSTR("abc", 9223372036854775807, 9223372036854775807)', ""),
    ],
)
def test_expression(expression, expected):
    assert value(f"SELECT ({expression} AS ?v) {{}}") == expected


def test_a_filter_accepts_a_tagged_text():
    query = 'SELECT (COUNT(*) AS ?v) { VALUES ?x { "a"@en ""@en "b" "" } FILTER(?x) }'
    assert value(query) == "2"
