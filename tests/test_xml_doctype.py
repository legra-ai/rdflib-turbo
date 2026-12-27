"""RDF/XML with a document type declaration reads as in RDFLib.

Older ontologies often declare their namespaces as entities, and some refer to
an external DTD. Such a DTD is never fetched: nothing listens on this address.
"""

import re
from urllib.parse import urljoin

import pytest
import rdflib
from rdflib_turbo import Graph

# bounded: one internal subset or external identifier for each kind of declaration.
DECLARATIONS = {
    "entities": '[<!ENTITY owl "http://www.w3.org/2002/07/owl#"><!ENTITY e "http://e.org/ns#">]',
    "owl api": '[\n    <!ENTITY owl "http://www.w3.org/2002/07/owl#">\n    <!ENTITY e "http://e.org/ns#">\n    <!ENTITY xsd "http://www.w3.org/2001/XMLSchema#" >\n]',
    "single quotes": "[<!ENTITY e 'http://e.org/ns#'>]",
    "comment": '[<!-- c --><!ENTITY e "http://e.org/ns#"><!-- > ]> \' " -->]',
    "comment apostrophe": '[<!-- don\'t --><!ENTITY e "http://e.org/ns#">]',
    "comment only": "[<!-- c -->]",
    "empty subset": "[]",
    "element": '[<!ELEMENT rdf:RDF ANY><!ENTITY e "http://e.org/ns#">]',
    "element model": '[<!ELEMENT a (b|c)*><!ELEMENT b (#PCDATA)><!ENTITY e "http://e.org/ns#">]',
    "notation": '[<!NOTATION n SYSTEM "n"><!ENTITY e "http://e.org/ns#">]',
    "notation public": '[<!NOTATION n PUBLIC "p"><!ENTITY e "http://e.org/ns#">]',
    "attlist implied": '[<!ATTLIST rdf:Description c CDATA #IMPLIED><!ENTITY e "http://e.org/ns#">]',
    "attlist default": '[<!ATTLIST e:p rdf:datatype CDATA "http://e.org/d"><!ENTITY e "http://e.org/ns#">]',
    "attlist xmlns": '[<!ATTLIST rdf:RDF xmlns:q CDATA "http://e.org/q#"><!ENTITY e "http://e.org/ns#">]',
    "attlist fixed base": '[<!ATTLIST rdf:RDF xml:base CDATA #FIXED "http://fixed.example/"><!ENTITY e "http://e.org/ns#">]',
    "attlist id": '[<!ATTLIST e:p id ID #IMPLIED><!ENTITY e "http://e.org/ns#">]',
    "attlist lang": '[<!ATTLIST e:p xml:lang NMTOKEN "de"><!ENTITY e "http://e.org/ns#">]',
    "repeated entity": '[<!ENTITY e "http://e.org/ns#"><!ENTITY e "http://other/">]',
    "nested entity": '[<!ENTITY h "http://e.org/"><!ENTITY e "&h;ns#">]',
    "nested later": '[<!ENTITY e "&h;ns#"><!ENTITY h "http://e.org/">]',
    "char ref entity": '[<!ENTITY e "http://e.org/&#110;s#">]',
    "double escaped": '[<!ENTITY e "a&#38;#38;b">]',
    "lt entity": '[<!ENTITY e "a&#38;#60;b">]',
    "gt entity": '[<!ENTITY e "a>b">]',
    "quote in entity": "[<!ENTITY e 'a\"b'>]",
    "apostrophe in entity": '[<!ENTITY e "a\'b">]',
    "empty entity": '[<!ENTITY e "">]',
    "entity newline": '[<!ENTITY e "a\nb">]',
    "markup entity": '[<!ENTITY e "<b>x</b>">]',
    "unused markup": '[<!ENTITY m "<b>x</b>"><!ENTITY e "http://e.org/ns#">]',
    "unused loop": '[<!ENTITY m "&m;"><!ENTITY e "http://e.org/ns#">]',
    "loop": '[<!ENTITY e "&e;">]',
    "undeclared": '[<!ENTITY z "z">]',
    "redefine lt": '[<!ENTITY lt "&#38;#60;"><!ENTITY e "http://e.org/ns#">]',
    "redefine amp": '[<!ENTITY amp "&#38;#38;"><!ENTITY e "http://e.org/ns#">]',
    "redefine apos": '[<!ENTITY apos "&#39;"><!ENTITY e "http://e.org/ns#">]',
    "parameter entity": '[<!ENTITY % p ""><!ENTITY e "http://e.org/ns#">]',
    "parameter entity used": "[<!ENTITY % p \"<!ENTITY e 'http://e.org/ns#'>\">%p;]",
    "external parameter": '[<!ENTITY % p SYSTEM "http://127.0.0.1:9/p.dtd"><!ENTITY e "http://e.org/ns#">]',
    "external parameter used": '[<!ENTITY e "http://e.org/ns#"><!ENTITY % p SYSTEM "http://127.0.0.1:9/p.dtd">%p;]',
    "external entity unused": '[<!ENTITY x SYSTEM "http://127.0.0.1:9/x"><!ENTITY e "http://e.org/ns#">]',
    "external entity used": '[<!ENTITY e SYSTEM "http://127.0.0.1:9/x">]',
    "unparsed entity": '[<!NOTATION n SYSTEM "n"><!ENTITY x SYSTEM "x.gif" NDATA n><!ENTITY e "http://e.org/ns#">]',
    "system": 'SYSTEM "http://127.0.0.1:9/rdf.dtd"',
    "system subset": 'SYSTEM "http://127.0.0.1:9/rdf.dtd" [<!ENTITY e "http://e.org/ns#">]',
    "public": 'PUBLIC "-//DUBLIN CORE//DCMES DTD 2002/07/31//EN" "http://127.0.0.1:9/dcmes.dtd"',
    "public subset": 'PUBLIC "-//W3C//DTD" "http://127.0.0.1:9/d.dtd" [<!ENTITY e "http://e.org/ns#">]',
    "pi in subset": '[<?t d?><!ENTITY e "http://e.org/ns#">]',
    "spaces": '  [ \n\t<!ENTITY e "http://e.org/ns#">\r\n ]  ',
    "entity spaces": '[<!ENTITY   e   "http://e.org/ns#"   >]',
    "entity newlines": '[<!ENTITY\ne\n"http://e.org/ns#"\n>]',
    "percent in value": '[<!ENTITY e "http://e.org/a%20b#">]',
    "name with dots": '[<!ENTITY a.b-c "x"><!ENTITY e "http://e.org/ns#">]',
    "non-ascii": '[<!ENTITY é "http://é.org/"><!ENTITY e "http://e.org/ns#">]',
    "bracket in value": '[<!ENTITY e "a]b">]',
    "bracket gt in value": '[<!ENTITY e "a]>b">]',
}
CONTENTS = {
    "plain": '<rdf:Description rdf:about="http://e.org/s"><e:p>v</e:p></rdf:Description>',
    "attribute": '<rdf:Description rdf:about="&e;s"><e:p rdf:resource="&e;o"/></rdf:Description>',
    "text": '<rdf:Description rdf:about="http://e.org/s"><e:p>a&e;b</e:p></rdf:Description>',
    "datatype": '<rdf:Description rdf:about="http://e.org/s"><e:p rdf:datatype="&e;d">1</e:p></rdf:Description>',
    "literal": '<rdf:Description rdf:about="http://e.org/s"><e:p rdf:parseType="Literal">a&e;b</e:p></rdf:Description>',
    "literal attribute": '<rdf:Description rdf:about="http://e.org/s"><e:p rdf:parseType="Literal"><b c="&e;"/></e:p></rdf:Description>',
    "property attribute": '<rdf:Description rdf:about="http://e.org/s" e:p="x&e;"/>',
    "predefined": '<rdf:Description rdf:about="http://e.org/s"><e:p>&lt;&amp;&apos;</e:p></rdf:Description>',
    "relative": '<rdf:Description rdf:about="s"><e:p>v</e:p></rdf:Description>',
}
RDF = '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" {}>{}</rdf:RDF>'
ELEMENTS = {
    name: RDF.format('xmlns:e="http://e.org/ns#"', text) for name, text in CONTENTS.items()
} | {
    "namespace": RDF.format('xmlns:e="&e;"', CONTENTS["plain"]),
    "base": RDF.format('xmlns:e="http://e.org/ns#" xml:base="&e;"', CONTENTS["relative"]),
}
# RDFLib declares the namespaces that an element of a literal uses, we those in scope.
NAMESPACES = re.compile(r' xmlns:\w+="[^"]*"')
BASE = "http://base.example/doc"
USES = {"attribute", "text", "datatype", "literal", "literal attribute", "property attribute"}
NOT_AN_IRI = "IRI reference"
# What we refuse and RDFLib reads: the error, and the contents that raise it.
REFUSED = {
    # RDFLib only warns about an IRI with such characters.
    "lt entity": (NOT_AN_IRI, {"attribute", "datatype", "namespace", "base"}),
    "gt entity": (NOT_AN_IRI, {"attribute", "datatype", "namespace", "base"}),
    "quote in entity": (NOT_AN_IRI, {"attribute", "datatype", "namespace", "base"}),
    "entity newline": (NOT_AN_IRI, {"attribute", "datatype", "base"}),
    "bracket in value": (NOT_AN_IRI, {"attribute", "datatype", "namespace", "base"}),
    "bracket gt in value": (NOT_AN_IRI, {"attribute", "datatype", "namespace", "base"}),
    "attlist default": ("literal datatype on resource property", {"attribute"}),
    "markup entity": ("entity with markup", {"text", "literal"}),
    "loop": ("recursive XML entity", {"plain", "predefined", "relative"}),
    "unused loop": ("recursive XML entity", set(ELEMENTS)),
    # RDFLib leaves out the text of an entity that it does not know.
    "system": ("external DTD and parameter entities were not read", USES | {"base"}),
    "public": ("external DTD and parameter entities were not read", USES | {"base"}),
    "external entity used": ("nothing external is ever fetched", {"text", "literal"}),
    "parameter entity used": (
        "external DTD and parameter entities were not read",
        USES | {"namespace", "base"},
    ),
}


@pytest.fixture(autouse=True)
def _text_as_written(monkeypatch):
    # RDFLib otherwise parses the literal and writes its own form of it.
    monkeypatch.setattr(rdflib, "NORMALIZE_LITERALS", False)


def statements(graph, document):
    graph.parse(data=document, format="xml", publicID=BASE)
    return {
        (
            subject,
            predicate,
            NAMESPACES.sub("", str(value)),
            # RDFLib keeps a relative datatype as it is.
            urljoin(BASE, getattr(value, "datatype", None) or ""),
        )
        for subject, predicate, value in graph
    }


@pytest.mark.parametrize("content", ELEMENTS)
@pytest.mark.parametrize("declaration", DECLARATIONS)
def test_a_document_type_declaration_reads_as_in_rdflib(declaration, content):
    document = f"<!DOCTYPE rdf:RDF {DECLARATIONS[declaration]}>{ELEMENTS[content]}"
    reason, contents = REFUSED.get(declaration, ("", ()))
    try:
        expected = statements(rdflib.Graph(), document)
    except Exception:
        reason, contents = "", (content,)
    if content not in contents:
        assert statements(Graph(), document) == expected
        return
    graph = Graph()
    with pytest.raises(ValueError, match=re.escape(reason)):
        graph.parse(data=document, format="xml", publicID=BASE)
    assert len(graph) == 0
