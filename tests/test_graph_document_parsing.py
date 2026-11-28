"""Native Graph.parse places dataset documents and remote JSON-LD contexts like RDFLib."""

import json

import pytest
import rdflib
import rdflib_turbo._parsing
from rdflib import Graph as ReferenceGraph
from rdflib import URIRef
from rdflib.compare import isomorphic
from rdflib.graph import Dataset as ReferenceDataset
from rdflib_turbo import Graph, StoreDataset

TRIG = """@prefix ex: <urn:document:> .
ex:a ex:p ex:b .
ex:g { ex:c ex:p ex:d . }
"""
NAMED = URIRef("urn:document:g")


@pytest.mark.parametrize("identifier", [None, URIRef("urn:document:mine")])
def test_trig_into_a_graph_keeps_named_graphs_in_their_store_contexts(identifier):
    expected = ReferenceGraph(identifier=identifier).parse(data=TRIG, format="trig")
    actual = Graph(identifier=identifier).parse(data=TRIG, format="trig")
    assert set(actual) == set(expected)
    assert len(actual) == len(expected) == 1
    for graph in (expected, actual):
        named = type(graph)(store=graph.store, identifier=NAMED)
        assert set(named) == {
            (URIRef("urn:document:c"), URIRef("urn:document:p"), URIRef("urn:document:d"))
        }


def test_trig_into_a_dataset_graph_matches_rdflib():
    selected = URIRef("urn:document:selected")
    expected = ReferenceDataset()
    expected.graph(selected).parse(data=TRIG, format="trig")
    actual = StoreDataset()
    actual.graph(selected).parse(data=TRIG, format="trig")
    assert set(actual.quads()) == set(expected.quads())


def context_document(tmp_path, name, context):
    path = tmp_path / name
    path.write_text(json.dumps({"@context": context}))
    return path.as_uri()


def documents(tmp_path):
    vocabulary = context_document(tmp_path, "vocabulary.jsonld", {"name": "urn:document:name"})
    nested = context_document(tmp_path, "nested.jsonld", {"label": "urn:document:label"})
    return [
        {"@context": vocabulary, "@id": "urn:document:a", "name": "A"},
        {"@context": [vocabulary, {"x": "urn:document:x"}], "@id": "urn:document:b", "x": "1"},
        {"@context": {"@import": vocabulary}, "@id": "urn:document:c", "name": "C"},
        {
            "@context": {"part": {"@id": "urn:document:part", "@context": nested}},
            "@id": "urn:document:d",
            "part": {"@id": "urn:document:e", "label": "E"},
        },
        {
            "@graph": [{"@context": vocabulary, "@id": "urn:document:f", "name": "F"}],
        },
    ]


@pytest.mark.parametrize("index", range(5))
def test_json_ld_remote_contexts_load_like_rdflib(tmp_path, index):
    document = json.dumps(documents(tmp_path)[index])
    expected = ReferenceGraph().parse(data=document, format="json-ld")
    actual = Graph().parse(data=document, format="json-ld")
    assert len(expected) > 0
    assert isomorphic(actual, expected)


def test_inline_json_ld_contexts_stay_on_the_native_parser(monkeypatch):
    def forbidden(*args, **kwargs):
        raise AssertionError("an inline context needs no document loader")

    monkeypatch.setattr(rdflib_turbo._parsing.plugin, "get", forbidden)
    document = json.dumps(
        {"@context": {"name": "urn:document:name"}, "@id": "urn:document:a", "name": "A"}
    )
    actual = Graph().parse(data=document, format="json-ld")
    assert len(actual) == 1


@pytest.mark.parametrize(
    "document",
    [
        "not json",
        '{"@context": "unterminated',
        "[1, 2]",
        '{"@context": null}',
        '{"@context": [{"name": "urn:document:name"}], "@id": "urn:document:a"}',
        '{"\\u0040id": "urn:document:a"}',
    ],
)
def test_documents_without_remote_contexts_are_not_selected(document):
    assert not rdflib_turbo._parsing.references_remote_context(document)


def test_escaped_context_keys_are_decoded_before_selection(tmp_path):
    vocabulary = context_document(tmp_path, "escaped.jsonld", {"name": "urn:document:name"})
    document = '{"\\u0040context": %s, "@id": "urn:document:a", "name": "A"}' % json.dumps(
        vocabulary
    )
    assert rdflib_turbo._parsing.references_remote_context(document)
    expected = ReferenceGraph().parse(data=document, format="json-ld")
    assert isomorphic(Graph().parse(data=document, format="json-ld"), expected)


def test_remote_context_parsing_keeps_the_document_base(tmp_path):
    vocabulary = context_document(tmp_path, "base.jsonld", {"name": "urn:document:name"})
    document = json.dumps({"@context": vocabulary, "@id": "relative", "name": "A"})
    expected = ReferenceGraph().parse(
        data=document, format="json-ld", publicID="http://example.org/base/"
    )
    actual = Graph().parse(data=document, format="json-ld", publicID="http://example.org/base/")
    assert set(actual) == set(expected)
    assert rdflib.URIRef("http://example.org/base/relative") in set(actual.subjects())
