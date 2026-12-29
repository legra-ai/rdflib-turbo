"""Compare SPARQL functions, operators, casts and aggregates with RDFLib.

Every one runs with every common type of argument. ``tests/sparql-reference.json`` holds
the answers of RDFLib alone: installed next to rdflib-turbo, ``import rdflib`` can answer
with turbo. ``tests/sparql-differences.json`` holds each known difference with its reason,
and tests/test_sparql_comparison.py fails for any other.

Check the recorded answers, or record them again for another RDFLib with ``--write``:

    uv run --isolated --no-project --with rdflib==7.6.0 python scripts/sparql_comparison.py
"""

from __future__ import annotations

import argparse
import json
import logging
import re
import sys
import warnings
from collections.abc import Iterator
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from functools import cached_property
from importlib.util import find_spec
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
REFERENCE = ROOT / "tests" / "sparql-reference.json"
DIFFERENCES = ROOT / "tests" / "sparql-differences.json"
XSD = "http://www.w3.org/2001/XMLSchema#"
BLANK_NODE = "blank node"
# The random label of a blank node, in RDFLib and in rdflib-turbo.
LABEL = re.compile(r"\bN?[0-9a-f]{28,32}\b")
# Answers by expression and argument. An empty answer is an unbound variable or an error.
Answers = dict[str, dict[str, str]]


def _xsd(text: str, datatype: str) -> str:
    return f'"{text}"^^xsd:{datatype}'


ARGUMENTS = {
    "text": '"abc"',
    "xsd:string": _xsd("abc", "string"),
    "text@en": '"abc"@en',
    "empty text": '""',
    "digits": '"12"',
    "integer": "12",
    "integer 0": "0",
    "decimal": "1.5",
    "double": "2.5e0",
    "float": _xsd("2.5", "float"),
    "long": _xsd("12", "long"),
    "big integer": "99999999999999999999",
    "NaN": _xsd("NaN", "double"),
    "INF": _xsd("INF", "double"),
    "boolean": "true",
    "boolean 1": _xsd("1", "boolean"),
    "dateTime": _xsd("2020-02-03T04:05:06", "dateTime"),
    "dateTime Z": _xsd("2020-02-03T04:05:06Z", "dateTime"),
    "dateTime +02:00": _xsd("2020-02-03T04:05:06.5+02:00", "dateTime"),
    "date": _xsd("2020-02-03", "date"),
    "time": _xsd("04:05:06", "time"),
    "duration": _xsd("P1Y2M3DT4H", "duration"),
    "dayTimeDuration": _xsd("PT36H", "dayTimeDuration"),
    "yearMonthDuration": _xsd("P1Y2M", "yearMonthDuration"),
    "gYear": _xsd("2020", "gYear"),
    "token": _xsd("abc", "token"),
    "anyURI": _xsd("http://a/b", "anyURI"),
    "own datatype": '"abc"^^<urn:t>',
    "invalid integer": _xsd("abc", "integer"),
    "IRI": "<http://a/b>",
    BLANK_NODE: "BNODE()",
    "unbound": "UNDEF",
}
FUNCTIONS = """STR LANG DATATYPE IRI URI BNODE ABS CEIL FLOOR ROUND STRLEN UCASE LCASE
    ENCODE_FOR_URI YEAR MONTH DAY HOURS MINUTES SECONDS TIMEZONE TZ MD5 SHA1 SHA256 SHA384
    SHA512 isIRI isBLANK isLITERAL isNUMERIC BOUND""".split()
TEXT_FUNCTIONS = "CONTAINS STRSTARTS STRENDS STRBEFORE STRAFTER".split()
CASTS = "string boolean integer decimal float double dateTime date time".split()
AGGREGATES = "COUNT SUM AVG MIN MAX SAMPLE GROUP_CONCAT".split()
EXPRESSIONS = [
    *(f"{name}(?x)" for name in FUNCTIONS),
    *(f"xsd:{name}(?x)" for name in CASTS),
    *("!?x", "-?x", "+?x", "?x && true", "?x || false"),
    *('IF(?x, "yes", "no")', 'COALESCE(?x, "none")'),
    *("CONCAT(?x)", 'CONCAT(?x, "z")', "CONCAT(?x, ?x)"),
    *("SUBSTR(?x, 2)", "SUBSTR(?x, 2, 1)", 'SUBSTR("abcdefghijklmnop", ?x)'),
    *('STRLANG(?x, "en")', 'STRLANG("a", ?x)', "STRDT(?x, <urn:t>)", 'STRDT("a", ?x)'),
    *('LANGMATCHES(?x, "*")', 'LANGMATCHES("abc", ?x)'),
    *("sameTerm(?x, ?x)", "?x = ?x", "?x != ?x", "?x < ?x", "?x <= ?x", "?x > ?x", "?x >= ?x"),
    *("?x IN (?x)", "?x NOT IN (1)", "?x IN ()", "?x NOT IN ()"),
    *(
        f"{name}({arguments})"
        for name in TEXT_FUNCTIONS
        for arguments in ('?x, "b"', '?x, "b"@en', '"zabcz", ?x', '"zabcz"@en, ?x', '?x, ""')
    ),
    *(
        expression
        for operator in "+-*/"
        for expression in (f"?x {operator} 2", f"2.5e0 {operator} ?x", f"?x {operator} ?x")
    ),
    *(
        f"?x {operator} {duration}"
        for operator in "+-"
        for duration in (_xsd("P1D", "dayTimeDuration"), _xsd("P1M", "yearMonthDuration"))
    ),
]
# Each argument alone, and together with a value of another type or a missing one.
COMPANIONS = ("", '"z"', "3", "UNDEF")
FIXED = {
    "DATATYPE(NOW())": "",
    "DATATYPE(RAND())": "",
    "isIRI(UUID())": "",
    "STRLEN(STRUUID())": "",
    **{
        f"{name}({distinct}{expression})": f"VALUES ?x {{ {values} }}"
        for name in AGGREGATES
        for distinct in ("", "DISTINCT ")
        for expression, values in (
            ("6 / ?x", "1 0 3"),
            ("?x + 1", "1 UNDEF 3"),
            ("?x - ?x", "1 2"),
        )
    },
    "COUNT(*)": "VALUES ?x { UNDEF 1 1 }",
    "COUNT(DISTINCT *)": "VALUES ?x { UNDEF 1 1 }",
    'GROUP_CONCAT(?x; SEPARATOR=", ")': 'VALUES ?x { "a" 1 "b"@en }',
    "COUNT(?missing)": "{ SELECT ?missing { VALUES ?x { 1 } } GROUP BY ?missing }",
    "COUNT(?group)": "{ SELECT (1 AS ?group) { ?x ?y ?z } GROUP BY ?x }",
    "COUNT(?end)": "<urn:absent> <urn:p>?/<urn:q>? ?end",
    'sameTerm(1 + "a", 1)': "",
    "COUNT(?having)": "{ SELECT (1 AS ?having) { VALUES (?x ?y) { (1 2) } } GROUP BY ?x HAVING(?y > 1) }",
    "COUNT(?left)": "VALUES ?left { 1 } OPTIONAL { VALUES ?left { 2 } }",
}


@dataclass(frozen=True)
class Case:
    """One query that gives one value, ?v."""

    expression: str
    argument: str
    pattern: str

    @cached_property
    def query(self) -> str:
        return f"PREFIX xsd: <{XSD}> SELECT ({self.expression} AS ?v) {{ {self.pattern} }}"

    def answer(self, graph: Any) -> str:
        try:
            rows = list(graph.query(self.query))
        except Exception:  # RDFLib raises exceptions of many types for a wrong argument.
            return ""
        return answer(rows[0][0], self.argument) if rows else ""

    @staticmethod
    def all() -> Iterator[Case]:
        for argument, term in ARGUMENTS.items():
            blank = argument == BLANK_NODE
            bind = "BIND(BNODE() AS ?x)" if blank else f"VALUES ?x {{ {term} }}"
            for expression in EXPRESSIONS:
                yield Case(expression, argument, bind)
            for companion in COMPANIONS:
                label = f"{argument}, {companion}" if companion else argument
                pattern = f"VALUES ?x {{ {term} {companion} }}" if companion else bind
                if companion and blank:
                    other = "?missing" if companion == "UNDEF" else companion
                    pattern = f"VALUES ?n {{ 1 2 }} BIND(IF(?n = 1, BNODE(), {other}) AS ?x)"
                for name in AGGREGATES:
                    yield Case(f"{name}(?x)", label, pattern)
                    yield Case(f"{name}(DISTINCT ?x)", label, pattern)
        for expression, pattern in FIXED.items():
            yield Case(expression, pattern, pattern)


def answer(term: Any, argument: str) -> str:
    """The term as a text that is equal for equal values of one datatype."""
    kind = type(term).__name__
    if term is None:
        return ""
    if kind == "URIRef":
        return f"<{term}>"
    if kind == "BNode":
        return "_:node"
    if kind != "Literal":
        return f"{kind} {term}"
    text, datatype = str(term), str(term.datatype or f"{XSD}string")
    if argument.startswith(BLANK_NODE):
        text, datatype = (LABEL.sub("node", part) for part in (text, datatype))
    if term.language:
        return f'"{text}"@{term.language.lower()}'
    if datatype.startswith(XSD):
        text = _canonical(text, datatype.removeprefix(XSD))
    return f'"{text}"^^{datatype.replace(XSD, "xsd:")}'


def _canonical(text: str, datatype: str) -> str:
    if datatype in ("float", "double"):
        return repr(float(text))
    if datatype in ("integer", "long", "decimal"):
        try:
            return format(Decimal(text).normalize(), "f")
        except InvalidOperation:
            return text
    if datatype == "dateTime":
        return text.replace("+00:00", "Z")
    return text


def run(graph: Any) -> Answers:
    answers: Answers = {}
    for case in Case.all():
        answers.setdefault(case.expression, {})[case.argument] = case.answer(graph)
    return answers


def load(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def save(path: Path, value: Any) -> None:
    text = json.dumps(value, ensure_ascii=False, indent=1)
    path.write_text(f"{text}\n", encoding="utf-8")


def differences(answers: Answers, others: Answers) -> Answers:
    """The answers that are not the same in the others."""
    found: Answers = {}
    for expression, by_argument in answers.items():
        for argument, text in by_argument.items():
            if others.get(expression, {}).get(argument) != text:
                found.setdefault(expression, {})[argument] = text
    return found


def known_differences() -> Answers:
    """The answers of rdflib-turbo that differ, from all groups of one reason."""
    known: Answers = {}
    for group in load(DIFFERENCES):
        for expression, by_argument in group["answers"].items():
            repeated = known.setdefault(expression, {}).keys() & by_argument.keys()
            if repeated:
                raise ValueError(f"{expression} is listed twice for {sorted(repeated)}")
            known[expression].update(by_argument)
    return known


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="record the answers again")
    options = parser.parse_args()
    if find_spec("rdflib_turbo"):
        print("Run this without rdflib-turbo in the environment", file=sys.stderr)
        return 2
    from rdflib import Graph

    logging.disable()
    warnings.simplefilter("ignore")
    answers = run(Graph())
    if options.write:
        save(REFERENCE, answers)
        return 0
    recorded = load(REFERENCE)
    changed = differences(answers, recorded) or differences(recorded, answers)
    if changed:
        print(json.dumps(changed, ensure_ascii=False, indent=1))
        print("RDFLib gives other answers than the recorded ones", file=sys.stderr)
        return 1
    print(f"RDFLib gives the {sum(map(len, answers.values()))} recorded answers")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
