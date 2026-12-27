"""Rare JSON-LD documents that RDFLib reads differently from the specification."""

import pytest
import rdflib
from rdflib import RDF, Literal, URIRef
from rdflib_turbo import Graph

SCOPED = '"Z": {"@id": "http://e.org/Z", "@context": {%s"t": "http://e.org/ok"}}'
REVERSE = (
    '{"@context": {' + SCOPED + '}, "@id": "http://e.org/s", "@type": "Z",'
    ' "@reverse": {"t": {"@id": "http://e.org/r"}}}'
)
# A type-scoped context does not propagate into another object. The map under @reverse
# counts as one in the specification, and not in RDFLib. Losing the statement without an
# error is still a bug for a replacement of RDFLib.
NOT_PROPAGATED = pytest.mark.xfail(reason="the specification drops the statement", strict=True)


def read(library, document):
    return library.Graph().parse(data=document, format="json-ld")


@pytest.mark.parametrize("extra", ['"@propagate": true, ', pytest.param("", marks=NOT_PROPAGATED)])
def test_a_type_scoped_term_inside_reverse_is_read(extra):
    document = REVERSE % extra
    expected = set(read(rdflib, document))

    assert len(expected) == 2
    assert set(Graph().parse(data=document, format="json-ld")) == expected


@pytest.mark.parametrize("extra", ['"@propagate": true, ', pytest.param("", marks=NOT_PROPAGATED)])
def test_a_type_scoped_context_applies_inside_a_term_with_its_own_context(extra):
    document = (
        '{"@context": {"Z": {"@id": "http://e.org/Z", "@context": {%s"n": "http://e.org/n",'
        ' "t": {"@id": "http://e.org/t", "@context": {"u": "http://e.org/u"}}}}},'
        ' "@id": "http://e.org/s", "@type": "Z", "t": {"@id": "http://e.org/r", "n": "w"}}'
    ) % extra
    expected = set(read(rdflib, document))

    assert len(expected) == 3
    assert set(Graph().parse(data=document, format="json-ld")) == expected


def test_a_type_scoped_term_inside_nest_is_read():
    """RDFLib drops the statement. The specification keeps it: @nest is no other object."""
    document = (
        '{"@context": {' + SCOPED % "" + '}, "@id": "http://e.org/s", "@type": "Z",'
        ' "@nest": {"t": "v"}}'
    )
    statement = (URIRef("http://e.org/s"), URIRef("http://e.org/ok"), Literal("v"))

    assert statement not in read(rdflib, document)
    assert statement in Graph().parse(data=document, format="json-ld")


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

    assert len(list(graph.subject_objects(RDF.rest))) == 3
    assert set(graph.objects(None, RDF.first)) == {
        URIRef("http://e.org/1"),
        URIRef("http://e.org/2"),
    }
    assert len(list(read(rdflib, document).subject_objects(RDF.first))) == 3
