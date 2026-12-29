"""An operator gives one answer, whatever way the engine takes to it.

The optimizer may sort the operands only if that changes neither the value nor the error.
So each pair of terms is asked with variables, with constants and mixed, in both orders,
and with a given value, which switches the optimizer off.
"""

import pytest
from rdflib import Literal, Variable
from rdflib_turbo import Graph


def xsd(text, datatype):
    return f'"{text}"^^<http://www.w3.org/2001/XMLSchema#{datatype}>'


TERMS = [
    "2",
    "2.0",
    "2e0",
    xsd("2", "float"),
    xsd("NaN", "double"),
    xsd("5", "byte"),
    "99999999999999999999",
    "true",
    "false",
    '""',
    '"a"',
    '"a"@en',
    '"b"@nl',
    xsd("a", "token"),
    xsd("x", "integer"),
    '"u"^^<urn:t>',
    xsd("2020-01-31T00:00:00", "dateTime"),
    xsd("2020-01-31T00:00:00Z", "dateTime"),
    xsd("2020-01-31T09:00:00+09:00", "dateTime"),
    xsd("2020-01-31", "date"),
    xsd("2020-01-31Z", "date"),
    xsd("10:00:00", "time"),
    xsd("10:00:00Z", "time"),
    xsd("P1M", "yearMonthDuration"),
    xsd("PT1H", "dayTimeDuration"),
    xsd("P1M1D", "duration"),
    xsd("2020", "gYear"),
    "<urn:a>",
]
OPERATORS = "= != < > <= >= + - * / && || sameTerm IN".split()
# The operator that gives the same with its operands in the other order.
MIRRORED = {"<": ">", ">": "<", "<=": ">=", ">=": "<="}
MIRRORED |= {operator: operator for operator in ("=", "!=", "&&", "||", "sameTerm", "*")}
INDICES = range(len(TERMS))
VALUES = " ".join(f"({index} {term})" for index, term in enumerate(TERMS))


def expression(operator, left, right):
    if operator == "sameTerm":
        return f"sameTerm({left}, {right})"
    return f"{left} IN ({right})" if operator == "IN" else f"{left} {operator} {right}"


def value(row, name):
    term = row.get(Variable(name))
    return term if term is None else term.n3()


def with_variables(operator, bindings):
    query = (
        f"SELECT ?i ?j ({expression(operator, '?x', '?y')} AS ?v) "
        f"{{ VALUES (?i ?x) {{ {VALUES} }} VALUES (?j ?y) {{ {VALUES} }} }}"
    )
    rows = Graph().query(query, initBindings=bindings).bindings
    return {(int(row[Variable("i")]), int(row[Variable("j")])): value(row, "v") for row in rows}


def with_a_constant(operator, bindings, constant_first):
    answers = {}
    for index, constant in enumerate(TERMS):
        operands = (constant, "?x") if constant_first else ("?x", constant)
        query = f"SELECT ?i ({expression(operator, *operands)} AS ?v) {{ VALUES (?i ?x) {{ {VALUES} }} }}"
        for row in Graph().query(query, initBindings=bindings).bindings:
            other = int(row[Variable("i")])
            answers[(index, other) if constant_first else (other, index)] = value(row, "v")
    return answers


def with_constants(operator, bindings):
    answers = {}
    for i in INDICES:
        select = " ".join(f"({expression(operator, TERMS[i], TERMS[j])} AS ?v{j})" for j in INDICES)
        (row,) = Graph().query(f"SELECT {select} {{}}", initBindings=bindings).bindings
        answers |= {(i, j): value(row, f"v{j}") for j in INDICES}
    return answers


@pytest.mark.parametrize("operator", OPERATORS)
def test_every_way_to_an_operator_gives_the_same_answer(operator):
    expected = with_variables(operator, {})
    assert len(expected) == len(TERMS) ** 2
    for bindings in ({}, {"other": Literal(1)}):
        assert with_variables(operator, bindings) == expected
        assert with_a_constant(operator, bindings, constant_first=True) == expected
        assert with_a_constant(operator, bindings, constant_first=False) == expected
        assert with_constants(operator, bindings) == expected
    if mirrored := MIRRORED.get(operator):
        other = with_variables(mirrored, {})
        assert {(j, i): answer for (i, j), answer in other.items()} == expected


def test_a_duration_can_be_added_to_a_date_and_a_date_not_to_a_duration():
    answers = with_variables("+", {})
    date, month = (
        TERMS.index(xsd("2020-01-31", "date")),
        TERMS.index(xsd("P1M", "yearMonthDuration")),
    )
    assert answers[date, month] == xsd("2020-02-29", "date")
    assert answers[month, date] is None
