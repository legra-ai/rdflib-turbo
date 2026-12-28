"""Random SPARQL queries with nested groups, dates, times and durations."""

from __future__ import annotations

from random import Random

XSD = "http://www.w3.org/2001/XMLSchema#"


def _typed(text: str, datatype: str) -> str:
    return f'"{text}"^^<{XSD}{datatype}>'


# RDFLib writes each of these terms back as it is here, except those with "Z".
MOMENTS = [
    _typed("2020-01-31T10:00:00", "dateTime"),
    _typed("2020-01-31T10:00:00Z", "dateTime"),
    _typed("2020-01-31T19:00:00+09:00", "dateTime"),
    _typed("2020-01-31", "date"),
    _typed("2020-01-31Z", "date"),
    _typed("2020-02-29", "date"),
    _typed("10:00:00", "time"),
    _typed("10:00:00Z", "time"),
    _typed("12:00:00+02:00", "time"),
]
DURATIONS = [
    _typed("P1M", "yearMonthDuration"),
    _typed("P1Y", "yearMonthDuration"),
    _typed("PT1H", "dayTimeDuration"),
    _typed("P1D", "dayTimeDuration"),
    _typed("P1M1D", "duration"),
]
OTHERS = [
    "1",
    "2",
    "2.0",
    _typed("2.5", "double"),
    "true",
    "false",
    '"a"',
    '"a"@en',
    "<urn:a>",
    "<urn:b>",
]
TERMS = MOMENTS + DURATIONS + OTHERS
SUBJECTS = ["<urn:a>", "<urn:b>", "<urn:c>"]
PREDICATES = ["<urn:p>", "<urn:q>", "<urn:r>"]
VARIABLES = ["?a", "?b", "?c", "?d"]
SELECT = "SELECT " + " ".join(VARIABLES) + " "


class QueryGenerator:
    """Writes queries. ``?given`` gets its value from outside, or a term takes its place."""

    def __init__(self, seed: int, *, calculate: bool = True, given: bool = False):
        self.random = Random(seed)
        self.calculate = calculate
        self.given = given

    def data(self) -> str:
        """Return triples in Turtle, with values of every kind."""
        return " ".join(
            f"{self.random.choice(SUBJECTS)} {self.random.choice(PREDICATES)} {term} ."
            for term in TERMS
            for _ in range(2)
        )

    def query(self) -> str:
        """Return a query that selects every variable but the given one."""
        return SELECT + self._group(3)[0]

    def _operand(self) -> str:
        if self.given and self.random.random() < 0.3:
            return "?given"
        if self.random.random() < 0.65:
            return self.random.choice(VARIABLES)
        return self.random.choice(TERMS)

    def _value(self) -> str:
        if not self.calculate or self.random.random() < 0.3:
            return self._operand()
        other = self.random.choice(DURATIONS) if self.random.random() < 0.6 else self._operand()
        return f"({self._operand()} {self.random.choice('++-*')} {other})"

    def _condition(self, depth: int) -> str:
        kind = self.random.random()
        if depth and kind < 0.15:
            word = self.random.choice(["EXISTS", "NOT EXISTS"])
            return f"{word} {self._group(depth - 1)[0]}"
        if depth and kind < 0.35:
            word = self.random.choice(["&&", "||"])
            return f"({self._condition(depth - 1)} {word} {self._condition(depth - 1)})"
        if depth and kind < 0.45:
            return f"(! {self._condition(depth - 1)})"
        if self.calculate and kind < 0.55:
            return f"BOUND({self.random.choice(VARIABLES)})"
        if self.calculate and kind < 0.65:
            return f"sameTerm({self._value()}, {self._value()})"
        operator = self.random.choice(["=", "=", "!=", "<", ">", "<=", ">="])
        return f"({self._value()} {operator} {self._value()})"

    def _triple(self) -> tuple[str, set[str]]:
        subject = self.random.choice([*VARIABLES[:2], *SUBJECTS[:1]])
        value = "?given" if self.given and self.random.random() < 0.2 else None
        value = value or self.random.choice(VARIABLES)
        text = f"{subject} {self.random.choice(PREDICATES)} {value} ."
        return text, {subject, value} & set(VARIABLES)

    def _group(self, depth: int) -> tuple[str, set[str]]:
        """Return a group and the variables that it can bind."""
        parts, scope = [], set()
        for _ in range(self.random.randint(1, 3)):
            text, names = self._part(depth, scope)
            parts.append(text)
            scope |= names
        if self.random.random() < 0.5:
            parts.append(f"FILTER({self._condition(min(depth, 2))})")
        return "{ " + " ".join(parts) + " }", scope

    def _part(self, depth: int, scope: set[str]) -> tuple[str, set[str]]:
        kind = self.random.random()
        free = [name for name in VARIABLES if name not in scope]
        if free and kind < 0.2:
            name = self.random.choice(free)
            return f"BIND({self._value()} AS {name})", {name}
        if kind < 0.3:
            name = self.random.choice(VARIABLES)
            values = " ".join(self.random.sample(TERMS, 3))
            return f"VALUES {name} {{ {values} }}", {name}
        if not depth or kind < 0.55:
            return self._triple()
        text, names = self._group(depth - 1)
        if kind < 0.65:
            return text, names
        if kind < 0.8:
            return f"OPTIONAL {text}", names
        if kind < 0.87:
            other, more = self._group(depth - 1)
            return f"{text} UNION {other}", names | more
        # A given value counts as a shared variable in MINUS, a term in its place doesn't.
        if kind < 0.92 and not self.given:
            return f"MINUS {text}", set()
        selected = self.random.sample(VARIABLES, 2)
        distinct = self.random.choice(["", "DISTINCT "])
        return f"{{ SELECT {distinct}{' '.join(selected)} {text} }}", set(selected)
