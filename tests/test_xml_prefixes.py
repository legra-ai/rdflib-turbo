"""The prefixes that an RDF/XML document gives a graph are those RDFLib gives it."""

import pytest
import rdflib
from rdflib_turbo import Dataset, Graph

RDF = 'xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"'


def document(content, declarations=""):
    return f"<rdf:RDF {RDF} {declarations}>{content}</rdf:RDF>"


def node(namespace, subject, prefix="ex", content="1"):
    return (
        f'<rdf:Description xmlns:{prefix}="{namespace}" rdf:about="{subject}">'
        f"<{prefix}:p>{content}</{prefix}:p></rdf:Description>"
    )


INNER = node("urn:b:", "urn:2")
# bounded: one small document for each way to declare a namespace.
DOCUMENTS = {
    "only rdf": document('<rdf:Description rdf:about="urn:1"/>'),
    "empty": document(""),
    "redefined": document(node("urn:a:", "urn:1") + INNER),
    "redefined and back": document(node("urn:a:", "urn:1") + INNER + node("urn:a:", "urn:3")),
    "three namespaces": document(node("urn:a:", "urn:1") + INNER + node("urn:c:", "urn:3")),
    "two prefixes for one namespace": document(
        node("urn:a:", "urn:1") + node("urn:a:", "urn:2", "fx")
    ),
    "nested": document(node("urn:a:", "urn:1", content=INNER)),
    "unused": document(node("urn:a:", "urn:1"), 'xmlns:unused="urn:unused:"'),
    "default": document(
        '<rdf:Description xmlns="urn:d:" rdf:about="urn:1"><p>1</p></rdf:Description>'
    ),
    "two defaults": document(
        '<rdf:Description xmlns="urn:d:" rdf:about="urn:1"><p>1</p></rdf:Description>'
        '<rdf:Description xmlns="urn:e:" rdf:about="urn:1"><p>1</p></rdf:Description>'
    ),
    "a prefix that RDFLib binds itself": document("", 'xmlns:schema="http://schema.org/"'),
    "another prefix for a known namespace": document(
        "", 'xmlns:names="http://xmlns.com/foaf/0.1/"'
    ),
    "in an XML literal": document(
        '<rdf:Description xmlns:ex="urn:a:" rdf:about="urn:1"><ex:p rdf:parseType="Literal">'
        '<x:a xmlns:x="urn:x:"/></ex:p></rdf:Description>'
    ),
    "entity": f'<!DOCTYPE rdf:RDF [<!ENTITY e "urn:entity:">]><rdf:RDF {RDF} xmlns:ex="&e;"/>',
}


@pytest.mark.parametrize("bind_namespaces", ("rdflib", "core", "none"))
@pytest.mark.parametrize("name", DOCUMENTS)
def test_rdf_xml_binds_the_prefixes_that_rdflib_binds(name, bind_namespaces):
    bound = []
    for kind in (rdflib.Graph, Graph):
        graph = kind(bind_namespaces=bind_namespaces)
        graph.parse(data=DOCUMENTS[name], format="xml")
        bound.append(list(graph.namespaces()))
    assert bound[1] == bound[0]


def test_an_undeclared_default_namespace_binds_nothing():
    # RDFLib binds the made-up prefix `default1` to an empty namespace here.
    text = document(
        '<rdf:Description xmlns="urn:d:" rdf:about="urn:1"><p>1</p>'
        '<rdf:type xmlns="" rdf:resource="urn:t"/></rdf:Description>'
    )
    bound = []
    for kind in (rdflib.Graph, Graph):
        graph = kind()
        graph.parse(data=text, format="xml")
        bound.append(set(graph.namespaces()))
    assert bound[0] - bound[1] == {("default1", rdflib.URIRef(""))}
    assert bound[1] < bound[0]


def test_rdf_xml_keeps_the_prefix_that_a_namespace_has():
    for kind in (rdflib.Graph, Graph):
        graph = kind()
        graph.bind("mine", "urn:a:")
        graph.parse(data=DOCUMENTS["redefined"], format="xml")
        bound = {prefix: str(uri) for prefix, uri in graph.namespaces() if "urn:" in uri}
        assert bound == {"mine": "urn:a:", "ex": "urn:b:"}


def test_rdf_xml_in_a_dataset_binds_its_prefixes():
    dataset = Dataset()
    dataset.parse(data=DOCUMENTS["redefined"], format="xml")
    graph = Dataset().graph(rdflib.URIRef("urn:g"))
    graph.parse(data=DOCUMENTS["redefined"], format="xml")
    for receiver in (dataset, graph):
        bound = {prefix: str(uri) for prefix, uri in receiver.namespaces() if "urn:" in uri}
        assert bound == {"ex": "urn:a:", "ex1": "urn:b:"}


def test_a_refused_rdf_xml_document_binds_nothing():
    graph = Graph()
    before = list(graph.store.namespaces())
    with pytest.raises(ValueError):
        graph.parse(data=DOCUMENTS["redefined"][:-3], format="xml")
    assert list(graph.store.namespaces()) == before
