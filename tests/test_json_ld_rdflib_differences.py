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
# counts as one in the specification, and not in RDFLib. Other statements without an error
# are still a bug for a replacement of RDFLib.
NOT_PROPAGATED = pytest.mark.xfail(reason="the specification reverts the context", strict=True)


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


@NOT_PROPAGATED
def test_a_type_scoped_context_applies_below_a_term_with_its_own_context():
    """This follows RDFLib. rdflib-turbo 0.2.32 used the outer context at the third level."""
    document = """{
      "@context": {
        "name": "http://e.org/name",
        "knows": {"@id": "http://e.org/knows", "@context": {}},
        "near": "http://e.org/near",
        "Person": {"@id": "http://e.org/P", "@context": {"name": "http://e.org/personName"}}
      },
      "@id": "urn:1",
      "@type": "Person",
      "knows": {"@id": "urn:2", "name": "b", "near": {"@id": "urn:3", "name": "c"}}
    }"""
    expected = set(read(rdflib, document))
    name = URIRef("http://e.org/personName")

    assert {(URIRef("urn:2"), name, Literal("b")), (URIRef("urn:3"), name, Literal("c"))} < expected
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


TYPES = (
    '{"@context": {"@version": 1.1, "n": "http://e.org/n", "m": "http://e.org/m",'
    ' "i": {"@id": "http://e.org/i", "@container": "@index"},'
    ' "A": {"@id": "http://e.org/A", "@context": {"n": "http://a.org/n"}},'
    ' "B": {"@id": "http://e.org/B", "@context": {"m": "http://b.org/m"}},'
    ' "N": {"@id": "http://e.org/N", "@context": null}},'
    ' "@id": "http://e.org/s", %s}'
)


def properties(graph):
    return {str(p) for p in graph.predicates() if p != RDF.type}


@pytest.mark.xfail(reason="the specification keeps the type-scoped context", strict=True)
def test_a_type_scoped_context_does_not_apply_in_an_index_map():
    document = TYPES % '"@type": "A", "i": {"x": {"@id": "http://e.org/r", "n": "v"}}'

    assert properties(read(rdflib, document)) == {"http://e.org/i", "http://e.org/n"}
    assert properties(Graph().parse(data=document, format="json-ld")) == {
        "http://e.org/i",
        "http://e.org/n",
    }


@pytest.mark.parametrize(
    ("body", "in_rdflib", "here"),
    [
        # The specification applies the type-scoped context inside @nest.
        ('"@type": "A", "@nest": {"n": "v"}', {"http://e.org/n"}, {"http://a.org/n"}),
        # The specification applies the contexts of all types. RDFLib takes the first type.
        (
            '"@type": ["A", "B"], "n": "v", "m": "w"',
            {"http://a.org/n", "http://e.org/m"},
            {"http://a.org/n", "http://b.org/m"},
        ),
        # The specification lets null remove the outer context. RDFLib ignores it.
        ('"@type": "N", "n": "v"', {"http://e.org/n"}, set()),
    ],
)
def test_type_scoped_contexts_follow_the_specification(body, in_rdflib, here):
    document = TYPES % body

    assert properties(read(rdflib, document)) == in_rdflib
    assert properties(Graph().parse(data=document, format="json-ld")) == here


def test_a_list_in_a_reverse_property_is_refused():
    """The specification forbids it. RDFLib reads it."""
    document = (
        '{"@context": {"l": {"@id": "http://e.org/l", "@container": "@list"}},'
        ' "@id": "http://e.org/s", "@reverse": {"l": {"@id": "http://e.org/r"}}}'
    )

    assert len(read(rdflib, document)) > 0
    with pytest.raises(ValueError, match="invalid reverse property value"):
        Graph().parse(data=document, format="json-ld")
