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
PREFIXES = ' xmlns:e="urn:e:" xmlns:f="urn:f:"'
WITH_DEFAULT = PREFIXES + ' xmlns="urn:d:"'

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
]

# What the root of the document declares, and the content.
NAMESPACES = [
    (PREFIXES, "<b/>"),
    (PREFIXES, "<e:b/>"),
    (PREFIXES, "<e:b><f:c/></e:b>"),
    (PREFIXES, "<e:b><e:c/></e:b>"),
    (PREFIXES, "<e:b/><e:c/>"),
    (PREFIXES, '<e:b e:z="1"/>'),
    (PREFIXES, '<b match="e:br"/>'),
    (PREFIXES, '<g:b xmlns:g="urn:g:"/>'),
    (PREFIXES, '<b xmlns:g="urn:g:"/>'),
    (PREFIXES, '<b xmlns:g="urn:g:"><g:c/></b>'),
    (PREFIXES, '<b xmlns="urn:x:"><c/></b>'),
    (PREFIXES, '<e:b><e:c xmlns:e="urn:other:"/></e:b>'),
    (PREFIXES, '<b xml:lang="en">x</b>'),
    (PREFIXES, '<e:b xml:space="preserve"> </e:b>'),
    (PREFIXES, "a <e:b>c</e:b> d <f:g/> h"),
    (PREFIXES, "<rdf:li/>"),
    (PREFIXES, "<e:b><!-- c --></e:b>"),
    (WITH_DEFAULT, "<b/>"),
    (WITH_DEFAULT, "<b><c/></b>"),
    (WITH_DEFAULT, "<e:b/>"),
    (WITH_DEFAULT, "<b><e:c><d/></e:c></b>"),
    (WITH_DEFAULT, '<b xmlns=""><c/></b>'),
]

# Exclusive canonical XML sorts attributes, declares the prefixes that they use, and
# keeps the prefix of an element. RDFLib does not, so its text may be no XML.
DIFFERENT = [
    ('<b z="1" a="2"/>', '<b z="1" a="2"></b>', '<b a="2" z="1"></b>'),
    (
        '<e:b f:z="1"/>',
        '<e:b xmlns:e="urn:e:" f:z="1"></e:b>',
        '<e:b xmlns:e="urn:e:" xmlns:f="urn:f:" f:z="1"></e:b>',
    ),
    (
        '<b f:type="xsd:date">1</b>',
        '<b f:type="xsd:date">1</b>',
        '<b xmlns:f="urn:f:" f:type="xsd:date">1</b>',
    ),
    (
        '<e:b xmlns:g="urn:e:"/>',
        '<g:b xmlns:g="urn:e:"></g:b>',
        '<e:b xmlns:e="urn:e:"></e:b>',
    ),
    (
        '<e:b><g:c xmlns:g="urn:e:"/></e:b>',
        '<e:b xmlns:e="urn:e:"><g:c></g:c></e:b>',
        '<e:b xmlns:e="urn:e:"><g:c xmlns:g="urn:e:"></g:c></e:b>',
    ),
    (
        '<c xmlns="urn:d:"><g:b xmlns:g="urn:d:"/></c>',
        '<c xmlns="urn:d:"><g:b></g:b></c>',
        '<c xmlns="urn:d:"><g:b xmlns:g="urn:d:"></g:b></c>',
    ),
]


@pytest.fixture(autouse=True)
def _text_as_written(monkeypatch):
    # RDFLib otherwise parses the literal and writes its own form of it.
    monkeypatch.setattr(rdflib, "NORMALIZE_LITERALS", False)


def objects(graph, content, namespaces=None):
    document = DOCUMENT.format(content)
    if namespaces is not None:
        document = document.replace(' xmlns:e="urn:e:"', namespaces)
    graph.parse(data=document, format="xml")
    return [(str(value), value.datatype) for value in graph.objects()]


@pytest.mark.parametrize("content", CONTENTS)
def test_text_is_the_same_as_in_rdflib(content):
    found = objects(Graph(), LITERAL.format(content))
    assert found == objects(rdflib.Graph(), LITERAL.format(content))
    assert found[0][1] == RDF.XMLLiteral


@pytest.mark.parametrize(("namespaces", "content"), NAMESPACES)
def test_the_same_namespaces_are_declared_as_in_rdflib(namespaces, content):
    literal = LITERAL.format(content)
    assert objects(Graph(), literal, namespaces) == objects(rdflib.Graph(), literal, namespaces)


@pytest.mark.parametrize(("content", "rdflib_text", "text"), DIFFERENT)
def test_the_known_differences(content, rdflib_text, text):
    literal = LITERAL.format(content)
    assert objects(Graph(), literal, PREFIXES) == [(text, RDF.XMLLiteral)]
    ((found, _),) = objects(rdflib.Graph(), literal, PREFIXES)
    assert found == rdflib_text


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


ROUND_TRIPS = [
    *((None, content) for content in CONTENTS),
    *NAMESPACES,
    *((PREFIXES, content) for content, _, _ in DIFFERENT),
]


@pytest.mark.parametrize("syntax", ["xml", "pretty-xml"])
@pytest.mark.parametrize(("namespaces", "content"), ROUND_TRIPS)
def test_the_text_survives_rdf_xml(namespaces, content, syntax):
    graph = Graph()
    ((text, datatype),) = objects(graph, LITERAL.format(content), namespaces)
    copy = Graph().parse(data=graph.serialize(format=syntax), format="xml")
    if syntax == "pretty-xml":
        # As in RDFLib, it writes a carriage return as it is, and XML reads that as a line feed.
        text = text.replace("\r\n", "\n").replace("\r", "\n")
    assert [(str(value), value.datatype) for value in copy.objects()] == [(text, datatype)]
