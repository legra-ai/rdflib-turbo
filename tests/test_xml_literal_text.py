"""The text of an RDF/XML `rdf:parseType="Literal"` is the text RDFLib gives."""

import pytest
import rdflib
from rdflib import Literal, URIRef
from rdflib.namespace import RDF
from rdflib_turbo import Graph

DOCUMENT = (
    "<!DOCTYPE rdf:RDF [<!ENTITY plain 'E&#x41;'>]>"
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">'
    '<rdf:Description rdf:about="urn:s">{}</rdf:Description></rdf:RDF>'
)
LITERAL = '<e:p rdf:parseType="Literal">{}</e:p>'
# RDFLib declares the namespaces that an element uses, we those in scope.
IN_SCOPE = ' xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:"'

CONTENTS = [
    "",
    "text",
    "&#x41;&#233;&#x1F600;",
    "&lt;&amp;&gt;&quot;&apos;",
    "a > b",
    "a&#13;b",
    "a&#13;&#10;b",
    "a\r\nb\rc",
    "a&amp;#xD;b",
    "<![CDATA[<x>&amp;&#xD;]]>",
    "a<![CDATA[b]]>c",
    "<![CDATA[a]]]]><![CDATA[>b]]>",
    "&plain;",
    "a<!-- c -->b",
    "a<!-- &#xD; > \" ' <b> -->b",
    "<!-- c --><b/><!-- c -->",
    'a<?target data > " &#xD;?>b',
    "a<?target?>b",
    "<b/>",
    "  <b />  ",
    "<b>x<c>y</c>&#13;</b>&#13;",
    '<b c="&#13;&#9;&#10;"/>',
    '<b c="x\ty\nz"/>',
    '<b c="&amp;#xD;"/>',
    '<b c="&lt;&gt;&amp;"/>',
    '<b c="a>b">&#13;</b>',
    "<b c='a\"b' d=\"a'b\"/>",
    "<b c='a\"&#39;b'/>",
    '<b c="&lt;!--"/>',
    '<b c="--&gt;"><!-- " --></b>',
    '<b c="&plain;"/>',
    '<b c=""/>',
    '<b z="1" a="2"/>',
]


@pytest.fixture(autouse=True)
def _text_as_written(monkeypatch):
    # RDFLib otherwise parses the literal and writes its own form of it.
    monkeypatch.setattr(rdflib, "NORMALIZE_LITERALS", False)


def objects(graph, content):
    graph.parse(data=DOCUMENT.format(content), format="xml")
    return [(str(value), value.datatype) for value in graph.objects()]


@pytest.mark.parametrize("content", CONTENTS)
def test_text_is_the_same_as_in_rdflib(content):
    ((text, datatype),) = objects(Graph(), LITERAL.format(content))
    assert [(text.replace(IN_SCOPE, ""), datatype)] == objects(
        rdflib.Graph(), LITERAL.format(content)
    )
    assert datatype == RDF.XMLLiteral


@pytest.mark.parametrize("text", ("a&#xD;b", "a<!-- c -->b", '<b c="&#xD;"></b>'))
def test_a_literal_with_a_written_datatype_keeps_its_text(text):
    written = f'<e:p rdf:datatype="{RDF.XMLLiteral}">{{}}</e:p>'
    escaped = text.replace("&", "&amp;").replace("<", "&lt;")
    assert objects(Graph(), written.format(escaped)) == [(text, RDF.XMLLiteral)]


def test_the_text_survives_writing_and_reading():
    graph = Graph()
    graph.parse(data=DOCUMENT.format(LITERAL.format('a&#13;<b c="&#13;"/>')), format="xml")
    for syntax in ("nt", "turtle", "xml", "json-ld"):
        copy = Graph().parse(data=graph.serialize(format=syntax), format=syntax)
        assert set(copy) == set(graph), syntax
    assert (URIRef("urn:s"), URIRef("urn:e:p"), None) in graph
    assert all(isinstance(value, Literal) for value in graph.objects())
