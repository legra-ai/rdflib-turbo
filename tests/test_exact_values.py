"""Numbers of any size, derived strings and exact terms in SPARQL results.

The expected values are those of the standard. RDFLib 7.6.0 on its own gives the same, but
it types a product as xsd:decimal, compares an integer with a double exactly, compares the
terms and not the values for IN, accepts values outside the range of xsd:long, cannot
round a decimal of more than 28 digits, and raises an exception for MIN and MAX over an expression error.
"""

import random

import pytest
from rdflib import Variable
from rdflib_turbo import Graph

XSD = "http://www.w3.org/2001/XMLSchema#"
BIG = "99999999999999999999"
TINY = "0.0000000000000000001"

EXPRESSIONS = [
    (f"{BIG} > 1", "true"),
    (f"-{BIG} < -5", "true"),
    (f"{BIG} < {BIG}9", "true"),
    (f'{BIG} = "0{BIG}"^^xsd:integer', "true"),
    (f"{BIG} = {BIG}.0", "true"),
    (f"{BIG} != 1", "true"),
    (f"{BIG} = 1e20", "true"),
    (f"{BIG} IN (1, {BIG}.0)", "true"),
    (f"{BIG} > 1.5e0", "true"),
    (f"{BIG}0.5 > {BIG}0.4", "true"),
    (f"{TINY} < 0.0000000000000000002", "true"),
    (f'"18446744073709551615"^^xsd:unsignedLong < {BIG}', "true"),
    ('"300000000000000000000"^^xsd:long > 1', None),
    (f'{BIG} != "a"', "true"),
    (f'"a" = {BIG}', "false"),
    (f'{BIG} NOT IN ("a", true, "a"@en)', "true"),
    (f'{BIG} IN ("a", {BIG})', "true"),
    (f'{BIG} = "2020-01-01"^^xsd:date', "false"),
    (f"{BIG} = <urn:a>", "false"),
    (f'{BIG} = "a"^^<urn:type>', None),
    (f"{BIG} + 1", ("100000000000000000000", "integer")),
    (f"{BIG} - {BIG}", ("0", "integer")),
    ("9223372036854775807 + 1", ("9223372036854775808", "integer")),
    (f"{BIG} * 2", ("199999999999999999998", "integer")),
    (f"{BIG} / 2", ("49999999999999999999.5", "decimal")),
    (f"{BIG} / 0", None),
    (f"-({BIG})", (f"-{BIG}", "integer")),
    (f"ABS(-{BIG})", (BIG, "integer")),
    ("ABS(-9223372036854775808)", ("9223372036854775808", "integer")),
    ("CEIL(170141183460469231731.5)", ("170141183460469231732", "decimal")),
    ("FLOOR(-170141183460469231731.5)", ("-170141183460469231732", "decimal")),
    ("ROUND(170141183460469231731.5)", ("170141183460469231732", "decimal")),
    ("ROUND(-170141183460469231731.5)", ("-170141183460469231731", "decimal")),
    (f"{BIG} + 0.5", (f"{BIG}.5", "decimal")),
    (f"0.1 + {TINY}", ("0.1000000000000000001", "decimal")),
    (f"isNumeric({BIG})", "true"),
    (f"IF({BIG}, 1, 2)", ("1", "integer")),
    (f'xsd:integer("{BIG}")', (BIG, "integer")),
    (f"xsd:double({BIG}) = 1e20", "true"),
    (f'xsd:float({BIG}.5) = "1e20"^^xsd:float', "true"),
    (f"CEIL({BIG})", (BIG, "integer")),
    (f"FLOOR(-{BIG}{BIG}.5)", ("-1" + "0" * 40, "decimal")),
    (f"ROUND(-{BIG}{BIG}.5)", (f"-{BIG}{BIG}", "decimal")),
    ('xsd:integer(" 1 ")', ("1", "integer")),
    ('xsd:decimal("\\t1.5\\n")', ("1.5", "decimal")),
    ('xsd:integer("1 2")', None),
    ('"a"^^xsd:token = "b"^^xsd:token', "false"),
    ('"a"^^xsd:token = "a"^^xsd:token', "true"),
    ('"a"^^xsd:normalizedString != "b"^^xsd:normalizedString', "true"),
    ('"en"^^xsd:language IN ("nl"^^xsd:language, "en"^^xsd:language)', "true"),
]


def terms(query):
    # Iterating over a result leaves out the rows without any value, as in RDFLib.
    rows = Graph().query(f"PREFIX xsd: <{XSD}> {query}").bindings
    values = [row.get(Variable("v")) for row in rows]
    return [None if value is None else value.n3().replace(XSD, "") for value in values]


@pytest.mark.parametrize(("expression", "expected"), EXPRESSIONS)
def test_expression(expression, expected):
    if isinstance(expected, str):
        expected = (expected, "boolean")
    if expected is not None:
        expected = '"{}"^^<{}>'.format(*expected)
    assert terms(f"SELECT ({expression} AS ?v) {{}}") == [expected]


@pytest.mark.parametrize(
    ("function", "values", "expected"),
    [
        ("SUM", f"{BIG} 1", '"100000000000000000000"^^<integer>'),
        ("SUM", "9223372036854775807 1", '"9223372036854775808"^^<integer>'),
        ("SUM", f"{BIG} -{BIG} 1.5", '"1.5"^^<decimal>'),
        ("SUM(DISTINCT", '"1"^^xsd:long "01"^^xsd:integer 1 1 4', '"7"^^<integer>'),
        ("AVG(DISTINCT", '"1"^^xsd:long "01"^^xsd:integer 1 1 4', '"1.75"^^<decimal>'),
        ("COUNT(DISTINCT", '"1"^^xsd:long "01"^^xsd:integer 1 1 4', '"4"^^<integer>'),
        ("GROUP_CONCAT(DISTINCT", '"a" "b" "a"', '"a b"'),
        ("AVG", f"{BIG} 1", '"50000000000000000000"^^<decimal>'),
        ("MIN", f"-{BIG} -5 {BIG}", f'"-{BIG}"^^<integer>'),
        ("MAX", f"-{BIG} -5 {BIG}", f'"{BIG}"^^<integer>'),
        *(
            (function, value, value.replace("xsd:", "<") + ">")
            for function in ("MIN", "MAX", "SAMPLE", "MIN(DISTINCT", "MAX(DISTINCT")
            for value in (
                '"1"^^xsd:long',
                '"01"^^xsd:integer',
                '"a"^^xsd:token',
                '"1.0"^^xsd:decimal',
            )
        ),
        ("MIN", '"1"^^xsd:long 2', '"1"^^<long>'),
        ("MAX", '"2"^^xsd:short 1', '"2"^^<short>'),
    ],
)
def test_aggregate(function, values, expected):
    call = f"{function} ?x))" if function.endswith("DISTINCT") else f"{function}(?x))"
    call = call[:-1] + " AS ?v)"
    assert terms(f"SELECT ({call} {{ VALUES ?x {{ {values} }} }}") == [expected]


def test_an_extreme_of_an_error_is_unbound():
    assert terms("SELECT (MIN(1 / ?x) AS ?v) { VALUES ?x { 0 1 } }") == [None]


@pytest.mark.parametrize("modifier", ["?v", "DESC(?v)"])
def test_order(modifier):
    expected = [
        f'"-{BIG}"^^<integer>',
        '"-5"^^<integer>',
        '"1"^^<integer>',
        '"1.5"^^<decimal>',
        '"9223372036854775807"^^<integer>',
        f'"{BIG}"^^<integer>',
        f'"{BIG}.5"^^<decimal>',
        '"b"',
        '"c"',
        '"a"@en',
        '"b"@en',
        '"a"@nl',
        '"0"^^<token>',
    ]
    if modifier != "?v":
        expected.reverse()
    mixed = [text.replace("<", "xsd:").replace(">", "") for text in expected]
    for seed in range(5):
        random.Random(seed).shuffle(mixed)
        values = " ".join(mixed)
        assert terms(f"SELECT ?v {{ VALUES ?v {{ {values} }} }} ORDER BY {modifier}") == expected
