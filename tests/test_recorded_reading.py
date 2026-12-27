"""Unusual input in every format gives what rdflib-turbo 0.2.32 read.

0.2.32 was the last release on Oxigraph's parsers. The record holds documents
with one hole, the values for it, and the result of each combination in 0.2.32.
A difference has to be listed there: under "changes" with the result now, or
under "bugs" until it is fixed.

`python tests/test_recorded_reading.py` prints the results of the installed
version in the form of the record's "results".
"""

import itertools
import json
from pathlib import Path

import pytest
import rdflib
from rdflib import BNode, Literal, URIRef
from rdflib_turbo import Dataset, Graph

RECORD = json.loads(
    (Path(__file__).parent / "fixtures" / "recorded_reading.json").read_text("utf-8")
)
BASE = "http://base.example/d/doc"
WITNESS = URIRef("http://w/s")
CASES = [(syntax, name) for syntax, documents in RECORD["documents"].items() for name in documents]


def values(name):
    return RECORD["values"][name.split(":")[0]]


def shown(term):
    if term is None:
        return ""
    if isinstance(term, BNode):
        return f"_:{term}"
    if isinstance(term, Literal):
        text = json.dumps(str(term), ensure_ascii=False)
        if term.language:
            return f"{text}@{term.language}"
        return text if term.datatype is None else f"{text}^^<{term.datatype}>"
    return f"<{term}>"


def canonical(statements):
    """The sorted statements under the blank node names that sort first."""
    nodes = sorted({term for row in statements for term in row if term.startswith("_:")})
    numbered = [f"_:{number}" for number in range(len(nodes))]
    namings = (dict(zip(nodes, order)) for order in itertools.permutations(numbered))
    return min(
        " . ".join(sorted(" ".join(naming.get(term, term) for term in row) for row in statements))
        for naming in namings
    )


def outcome(syntax, name, value):
    """The statements of the document, or the type of its error."""
    document = RECORD["documents"][syntax][name].replace("@@", value)
    quads = syntax in ("nquads", "trig")
    graph = Dataset() if quads else Graph()
    try:
        graph.parse(data=document.encode(), format=syntax, publicID=BASE)
    except Exception as error:
        assert len(graph) == 0
        return f"! {type(error).__name__}"
    rows = [row for row in (graph.quads() if quads else graph) if row[0] != WITNESS]
    return canonical([[shown(term) for term in row] for row in rows])


def results(syntax, name):
    return {value: outcome(syntax, name, value) for value in values(name)}


def expected(syntax, name):
    recorded = dict(zip(values(name), RECORD["results"][syntax][name], strict=True))
    for change in RECORD["changes"].values():
        recorded |= change.get(syntax, {}).get(name, {})
    return recorded


def bugs():
    for reason, documents in RECORD["bugs"].items():
        for syntax, name, value in documents:
            yield pytest.param(
                syntax, name, value, marks=pytest.mark.xfail(strict=True, reason=reason)
            )


@pytest.mark.parametrize(("syntax", "name"), CASES)
def test_unusual_input_reads_as_recorded(syntax, name):
    known = {tuple(case) for cases in RECORD["bugs"].values() for case in cases}
    found, recorded = results(syntax, name), expected(syntax, name)
    differences = {
        value: (recorded[value], found[value])
        for value in recorded
        if found[value] != recorded[value] and (syntax, name, value) not in known
    }
    assert differences == {}


@pytest.mark.parametrize(("syntax", "name", "value"), list(bugs()))
def test_known_bugs(syntax, name, value):
    # Strict: this fails when a bug is fixed. Then remove it from the record
    # and from the known differences in the README.
    assert outcome(syntax, name, value) == expected(syntax, name)[value]


@pytest.mark.parametrize("syntax", ("nt", "turtle", "xml", "json-ld"))
def test_rdflib_reads_unusual_terms_as_written(syntax):
    graph = Graph()
    graph.bind("é", "http://e.org/é#")
    subject, predicate = URIRef("http://e.org/s"), URIRef("http://e.org/p")
    for local in (
        "a",
        "é",
        "日本",
        "1a",
        "a.b",
        "a.",
        "-a",
        "a%20b",
        "a~b",
        "a(b)",
        "a:b",
        "",
    ):
        graph.add((URIRef(f"http://e.org/é#{local}"), predicate, URIRef(f"http://e.org/é#{local}")))
    for text in RECORD["values"]["text"]:
        if syntax != "xml" or all(c.isprintable() or c in "\t\n" for c in text):
            graph.add((subject, predicate, Literal(text)))
            graph.add((subject, predicate, Literal(text, lang="en-US")))
            graph.add((subject, predicate, Literal(text, datatype=URIRef("http://e.org/d"))))
    written = graph.serialize(format=syntax)
    assert set(rdflib.Graph().parse(data=written, format=syntax)) == set(graph)


if __name__ == "__main__":
    found = {}
    for syntax, name in CASES:
        found.setdefault(syntax, {})[name] = list(results(syntax, name).values())
    print(json.dumps(found, ensure_ascii=False))
