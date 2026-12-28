"""What N3 input gives today, first recorded with rdflib-turbo 0.2.32.

This is a record, not a specification. RDFLib keeps a formula as a QuotedGraph
and reads variables; here a Graph refuses a formula that has statements, and
variables are refused everywhere. Until 0.2.36 a Graph lost those statements.
Since 0.2.50 our own codec reads N3: literal subjects, literal and blank node
predicates, @forSome and @keywords give what RDFLib gives.
"""

import itertools
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from rdflib import URIRef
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
    if isinstance(expected, str):
        with pytest.raises(ValueError) as error:
            graph.parse(data=data, format="n3")
        assert f"{type(error.value).__name__}: {error.value}" == expected
        assert len(graph) == 0
        return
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


FORMULA = "@prefix : <urn:e:> .\n:kept :p :o .\n:a :says { :x :y :z } .\n"
# bounded: one entry for each way to reach a single graph.
SINGLE_GRAPHS = {
    "graph": Graph,
    "graph of a dataset": lambda: Dataset().graph(URIRef("urn:g")),
    "default graph of a dataset": lambda: Dataset().default_graph,
}


@pytest.mark.parametrize("source", ("data", "file", "guessed format", "open file"))
@pytest.mark.parametrize("receiver", SINGLE_GRAPHS)
def test_a_formula_in_a_single_graph_raises_and_changes_nothing(receiver, source, tmp_path):
    path = tmp_path / "formula.n3"
    path.write_text(FORMULA)
    graph = SINGLE_GRAPHS[receiver]()
    before = (URIRef("urn:before"), URIRef("urn:p"), URIRef("urn:o"))
    graph.add(before)
    namespaces = list(graph.store.namespaces())
    with pytest.raises(ValueError, match=r"N3 formulas .* would be lost"):
        if source == "data":
            graph.parse(data=FORMULA, format="n3")
        elif source == "file":
            graph.parse(str(path), format="n3")
        elif source == "guessed format":
            graph.parse(path)
        else:
            with path.open("rb") as file:
                graph.parse(file=file, format="n3")
    assert set(graph) == {before}
    assert len(list(graph.store.triples((None, None, None)))) == 1
    assert list(graph.store.namespaces()) == namespaces


def test_a_formula_raises_through_the_import_alias():
    # A source checkout has no site-packages .pth; run its exact line first.
    pth = Path(__file__).resolve().parents[1] / "python/rdflib_turbo_alias.pth"
    script = pth.read_text() + (
        "import sys, rdflib\n"
        "graph = rdflib.Graph()\n"
        "assert getattr(rdflib, '__turbo__', False)\n"
        "try:\n"
        "    graph.parse(data=sys.stdin.read(), format='n3')\n"
        "except ValueError as error:\n"
        "    print(len(graph), error)\n"
    )
    result = subprocess.run(
        [sys.executable, "-c", script],
        input=FORMULA,
        capture_output=True,
        text=True,
        env=os.environ | {"RDFLIB_TURBO_ALIAS": "1", "TURBO_ALIAS": "1"},
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.startswith("0 N3 formulas ({ ... }) are not supported in a Graph yet")
