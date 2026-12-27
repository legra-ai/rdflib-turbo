"""JSON-LD contexts that apply as in RDFLib, and the rare documents that differ from it."""

import pytest
import rdflib
from rdflib import RDF, Literal, URIRef
from rdflib_turbo import Graph

CONTEXT = """{
  "@context": {
    "@version": 1.1,
    "n": "http://e.org/n",
    "m": "http://e.org/m",
    "q": "http://e.org/q",
    "i": {"@id": "http://e.org/i", "@container": "@index"},
    "l": {"@id": "http://e.org/l", "@container": "@list"},
    "p": {"@id": "http://e.org/p", "@context": {}},
    "r": {"@id": "http://e.org/r", "@context": {"n": "http://r.org/n"}},
    "f": {"@id": "http://e.org/f", "@context": {"@propagate": false, "n": "http://f.org/n"}},
    "A": {"@id": "http://e.org/A", "@context": {"@language": "de", "n": "http://a.org/n"}},
    "B": {"@id": "http://e.org/B", "@context": {"m": "http://b.org/m"}},
    "N": {"@id": "http://e.org/N", "@context": null},
    "P": {"@id": "http://e.org/P", "@context": {"@protected": true, "n": "http://p.org/n"}}
  },
  "@id": "urn:1",
  %s
}"""


def read(library, body):
    return library.Graph().parse(data=CONTEXT % body, format="json-ld")


def ours(body):
    return Graph().parse(data=CONTEXT % body, format="json-ld")


def properties(graph):
    return {str(p) for p in graph.predicates() if p != RDF.type}


@pytest.mark.parametrize(
    "body",
    [
        # Read by the specification from 0.2.38 on: the context of the type did not apply.
        '"@type": "A", "p": {"@id": "urn:2", "n": "v"}',
        '"@type": "A", "@reverse": {"q": {"@id": "urn:2"}, "n": {"@id": "urn:3"}}',
        # The third level follows RDFLib: 0.2.32 used the outer context there.
        '"@type": "A", "p": {"@id": "urn:2", "n": "v", "q": {"@id": "urn:3", "n": "w"}}',
        # Read by the specification from 0.2.38 on: the context of the type did apply.
        '"@type": "A", "i": {"x": {"@id": "urn:2", "n": "v"}}',
        '"@type": "A", "@nest": {"n": "v"}',
        # This follows RDFLib: 0.2.32 applied the context of the term.
        '"f": {"@id": "urn:2", "n": "v"}',
        # These have always been read alike.
        '"@type": "A", "q": {"@id": "urn:2", "n": "v"}',
        '"r": {"@id": "urn:2", "n": "v", "q": {"@id": "urn:3", "n": "w"}}',
    ],
)
def test_a_context_applies_as_in_rdflib(body):
    expected = set(read(rdflib, body))

    assert len(expected) >= 2
    assert set(ours(body)) == expected


@pytest.mark.parametrize(
    ("body", "in_rdflib", "here"),
    [
        # The specification applies the contexts of all types. RDFLib takes the first type,
        # and 0.2.32 took the last one in alphabetical order.
        (
            '"@type": ["A", "B"], "n": "v", "m": "w"',
            {"http://a.org/n", "http://e.org/m"},
            {"http://a.org/n", "http://b.org/m"},
        ),
        # The specification lets null remove the outer context. RDFLib ignores it.
        ('"@type": "N", "n": "v"', {"http://e.org/n"}, set()),
        # The specification lets the context of a term replace protected terms.
        (
            '"@type": "P", "r": {"n": "v"}',
            {"http://e.org/r", "http://p.org/n"},
            {"http://e.org/r", "http://r.org/n"},
        ),
    ],
)
def test_the_rest_follows_the_specification(body, in_rdflib, here):
    assert properties(read(rdflib, body)) == in_rdflib
    assert properties(ours(body)) == here


def test_a_list_item_that_names_a_null_term_has_no_first():
    """The specification leaves out rdf:first. RDFLib reads the term as a relative IRI."""
    document = """{
      "@context": {
        "t": null,
        "l": {"@id": "http://e.org/l", "@type": "@vocab", "@container": "@list"}
      },
      "@id": "http://e.org/s",
      "l": ["http://e.org/1", "t", "http://e.org/2"]
    }"""
    graph = Graph().parse(data=document, format="json-ld")
    expected = rdflib.Graph().parse(data=document, format="json-ld")

    assert len(list(graph.subject_objects(RDF.rest))) == 3
    assert set(graph.objects(None, RDF.first)) == {
        URIRef("http://e.org/1"),
        URIRef("http://e.org/2"),
    }
    assert len(list(expected.subject_objects(RDF.first))) == 3


def test_a_null_term_as_datatype_gives_a_plain_string():
    """The specification refuses it. RDFLib reads it."""
    document = (
        '{"@context": {"t": null}, "@id": "urn:s", "http://e.org/p": {"@value": "v", "@type": "t"}}'
    )

    for library in (rdflib.Graph, Graph):
        graph = library().parse(data=document, format="json-ld")
        assert list(graph.objects()) == [Literal("v")]


def test_a_list_in_a_reverse_property_is_refused():
    """The specification forbids it. RDFLib reads it."""
    body = '"@reverse": {"l": {"@id": "http://e.org/r"}}'

    assert len(read(rdflib, body)) > 0
    with pytest.raises(ValueError, match="invalid reverse property value"):
        ours(body)


def test_a_datatype_that_is_no_term_is_resolved_against_the_base():
    """RDFLib gives a plain string. 0.2.32 resolved the name, and so do we."""
    document = '{"@id": "urn:s", "urn:p": {"@value": "v", "@type": "x"}}'
    arguments = {"data": document, "format": "json-ld", "publicID": "http://e.org/d/"}

    assert list(rdflib.Graph().parse(**arguments).objects()) == [Literal("v")]
    assert list(Graph().parse(**arguments).objects()) == [
        Literal("v", datatype=URIRef("http://e.org/d/x"))
    ]
