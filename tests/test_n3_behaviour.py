"""What N3 without formulas and variables gives, first recorded with rdflib-turbo 0.2.32.

Since 0.2.53 our own codec reads N3: literal subjects, literal and blank node
predicates, @forSome and @keywords give what RDFLib gives. Formulas and variables
are in test_n3_formulas.py.
"""

import itertools
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from rdflib import URIRef
from rdflib.graph import QuotedGraph
from rdflib_turbo import Dataset, Graph

RECORD = Path(__file__).parent / "fixtures" / "n3_behaviour.json"
CASES = json.loads(RECORD.read_text())
CONTAINERS = {"graph": Graph, "dataset": Dataset}


def shown(term):
    return "" if term is None else term.n3().replace("<urn:e:", "<:")


def canonical(statements):
    """Sorted statements under the blank node names that sort first."""
    nodes = sorted({term for row in statements for term in row if term.startswith("_:")})
    numbered = [f"_:{number}" for number in range(len(nodes))]
    namings = (dict(zip(nodes, order)) for order in itertools.permutations(numbered))
    return min(
        sorted(" ".join(naming.get(term, term) for term in row) for row in statements)
        for naming in namings
    )


@pytest.mark.parametrize("name", CASES)
@pytest.mark.parametrize("container", CONTAINERS)
def test_n3_input_gives_what_is_recorded(container, name):
    data = "@prefix : <urn:e:> .\n" + CASES[name]["text"]
    expected = CASES[name][container]
    graph = CONTAINERS[container]()
    graph.parse(data=data, format="n3")
    rows = graph.quads() if container == "dataset" else graph
    assert canonical([[shown(term) for term in row] for row in rows]) == expected


# Without a declaration, the empty prefix stands for the base with "#", as in RDFLib.
UNDECLARED = {
    "document": (":s :p :o .", ["http://doc.org/d#"]),
    "base": ("@base <http://a.org/x> . :s :p :o .", ["http://a.org/x#"]),
    "every base": (
        "@base <http://a.org/x> . :s :p :o . @base <http://b.org/z/> . :s :p :o .",
        ["http://a.org/x#", "http://b.org/z/#"],
    ),
    "declared": (
        "@base <http://a.org/x> . @prefix : <urn:e:> . @base <http://b.org/z> . :s :p :o .",
        ["urn:e:"],
    ),
    "a base after the first names": (
        ":s :p :o . @base <http://a.org/x> . :s :p :o .",
        ["http://doc.org/d#", "http://a.org/x#"],
    ),
    "declared after the first names": (
        ":s :p :o . @prefix : <urn:e:> . :s :p :o .",
        ["http://doc.org/d#", "urn:e:"],
    ),
    "relative base": ("@base <y/> . :s :p :o .", ["http://doc.org/y/#"]),
    # RDFLib gives http://a.org/x#f#s, which is no IRI.
    "base with a fragment": ("@base <http://a.org/x#f> . :s :p :o .", ["http://a.org/x#"]),
}


@pytest.mark.parametrize("name", UNDECLARED)
@pytest.mark.parametrize("container", CONTAINERS)
def test_an_undeclared_empty_prefix_follows_the_base(container, name):
    text, namespaces = UNDECLARED[name]
    graph = CONTAINERS[container]()
    graph.parse(data=text, format="n3", publicID="http://doc.org/d")
    rows = graph.quads() if container == "dataset" else graph
    expected = {tuple(URIRef(space + part) for part in "spo") for space in namespaces}
    assert {row[:3] for row in rows} == expected


USED = {
    "statement": ":s :p :o .",
    "after another statement": "<urn:s> <urn:p> <urn:o> . <urn:s> <urn:p> :o .",
    "list": "<urn:s> <urn:p> (1 :o) .",
    "formula": "<urn:s> <urn:p> { <urn:s> <urn:p> :o } .",
    "only the colon": "<urn:s> <urn:p> : .",
    "datatype": '<urn:s> <urn:p> "1"^^:o .',
}


@pytest.mark.parametrize("in_document", [False, True])
@pytest.mark.parametrize("base", ["http://a.org/x y", "http://[a.org/x", "http://a.org/%zz"])
@pytest.mark.parametrize("name", USED)
@pytest.mark.parametrize("container", CONTAINERS)
def test_an_undeclared_empty_prefix_needs_a_base_that_is_an_iri(container, name, base, in_document):
    graph = CONTAINERS[container]()
    text = f"@base <{base}> . {USED[name]}" if in_document else USED[name]
    with pytest.raises(ValueError):
        graph.parse(data=text, format="n3", publicID="http://doc.org/d" if in_document else base)
    assert len(graph) == 0


FORMULA = "@prefix : <urn:e:> .\n:kept :p :o .\n:a :says { :x :y :z } .\n"
# bounded: one entry for each way to reach a graph.
RECEIVERS = {
    "graph": Graph,
    "graph of a dataset": lambda: Dataset().graph(URIRef("urn:g")),
    "default graph of a dataset": lambda: Dataset().default_graph,
    "dataset": Dataset,
}


@pytest.mark.parametrize("source", ("data", "file", "guessed format", "open file"))
@pytest.mark.parametrize("receiver", RECEIVERS)
def test_a_formula_can_come_from_every_source(receiver, source, tmp_path):
    path = tmp_path / "formula.n3"
    path.write_text(FORMULA)
    graph = RECEIVERS[receiver]()
    graph.add((URIRef("urn:before"), URIRef("urn:p"), URIRef("urn:o")))
    if source == "data":
        graph.parse(data=FORMULA, format="n3")
    elif source == "file":
        graph.parse(str(path), format="n3")
    elif source == "guessed format":
        graph.parse(path)
    else:
        with path.open("rb") as file:
            graph.parse(file=file, format="n3")
    assert len(graph) == 3
    formula = next(iter(graph.objects(URIRef("urn:e:a"))))
    assert isinstance(formula, QuotedGraph) and len(formula) == 1


def test_a_formula_can_be_read_through_the_import_alias():
    # A source checkout has no site-packages .pth; run its exact line first.
    pth = Path(__file__).resolve().parents[1] / "python/rdflib_turbo_alias.pth"
    script = pth.read_text() + (
        "import sys, rdflib\n"
        "from rdflib import Graph, RDF, URIRef\n"
        "assert getattr(rdflib, '__turbo__', False)\n"
        "graph = Graph().parse(data=sys.stdin.read(), format='n3')\n"
        "formula = next(graph.objects(URIRef('urn:e:a')))\n"
        "again = Graph(graph.store.backend, graph.identifier)\n"
        "print(type(formula).__name__, isinstance(formula, Graph), len(graph), len(again))\n"
    )
    result = subprocess.run(
        [sys.executable, "-c", script],
        input=FORMULA,
        capture_output=True,
        text=True,
        env=os.environ | {"RDFLIB_TURBO_ALIAS": "1", "TURBO_ALIAS": "1"},
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.split() == ["QuotedGraph", "True", "2", "0"]


@pytest.mark.parametrize("format", ["n3", "turtle"])
def test_names_have_only_characters_that_an_iri_can_have(format):
    document = "@prefix : <http://e/> . :a{} :b :c ."
    for character in ("\uffef", "\U0002fa1d"):
        graph = Graph().parse(data=document.format(character), format=format)
        assert set(graph.subjects()) == {URIRef(f"http://e/a{character}")}
    for character in ("\U000e01ef", "\U000effff"):
        with pytest.raises(ValueError, match="not a valid IRI"):
            Graph().parse(data=document.format(character), format=format)
