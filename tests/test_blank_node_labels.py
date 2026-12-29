"""The labels of blank nodes that a user sees, also where they look like made ones."""

import json

import pytest
import rdflib
import rdflib.compare
import rdflib_turbo
from rdflib import BNode, URIRef

P = URIRef("urn:p")
# The codecs call a node without a name `_-7`, and a document's own `_:_-7` something else.
LABELS = ("_-7", "_-d_-7", "_-x612e", "x")
TURTLE = "".join(f"_:{label} <urn:p> _:{label} . [] <urn:p> ( [] ) .\n" for label in LABELS)
JSON_LD = json.dumps([{"@id": f"_:{label}", "urn:p": {"@id": f"_:{label}"}} for label in LABELS])


def named(graph):
    """The nodes that point to themselves: those with a name in the documents."""
    return sorted(str(s) for s, _, o in graph.triples((None, P, None)) if s == o)


@pytest.mark.parametrize("first", ["turtle", "json-ld"])
def test_json_ld_keeps_the_labels_and_turtle_scopes_them_as_in_rdflib(first):
    documents = {"turtle": TURTLE, "json-ld": JSON_LD}
    order = [first, *(documents.keys() - {first})]
    results = []
    for module in (rdflib, rdflib_turbo):
        graph = module.Graph()
        for name in order:
            graph.parse(data=documents[name], format=name)
        nodes = named(graph)
        assert len(nodes) == 2 * len(LABELS), nodes
        results.append([node for node in nodes if len(node) < 20])
        # The nodes of the Turtle document are others, whatever their labels.
        for label in LABELS:
            assert list(graph.triples((BNode(label), None, None))) == [
                (BNode(label), P, BNode(label))
            ]
    assert results == [sorted(LABELS), sorted(LABELS)]


@pytest.mark.parametrize("label", ["_-7", "_-d_-7", "0", "a.", "b0", "g0", "é", "a.b"])
def test_json_ld_gives_the_labels_that_rdflib_gives(label):
    text = json.dumps({"@id": f"_:{label}", "urn:p": [{"@id": f"_:{label}"}, {"urn:q": 1}]})
    results = []
    for module in (rdflib, rdflib_turbo):
        graph = module.Graph()
        graph.parse(data=text, format="json-ld")
        assert len(graph) == 3
        assert list(graph.objects(BNode(label), P)).count(BNode(label)) == 1
        results.append(named(graph))
    assert results == [[label], [label]]


def test_a_kept_label_can_be_written_and_read_again():
    graph = rdflib_turbo.Graph()
    graph.parse(data=JSON_LD, format="json-ld")
    for _ in range(3):
        again = rdflib_turbo.Graph()
        again.parse(data=graph.serialize(format="json-ld"), format="json-ld")
        assert set(again) == set(graph)
        graph = again
    for name in ("turtle", "nt", "xml", "n3"):
        other = rdflib_turbo.Graph()
        other.parse(data=graph.serialize(format=name), format=name)
        assert rdflib.compare.isomorphic(other, graph), name
