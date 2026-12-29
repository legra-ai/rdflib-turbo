"""xsd:anyURI follows owlrl's check of a URI reference, except for a leading "?".

owlrl's documentation names the RFC for URIs, and RFC 3986 allows "?x". XML Schema 1.1
has no syntax rules for the datatype, so nothing else in rdflib-turbo refuses a text.
"""

import pytest
from owlrl import DeductiveClosure, OWLRL_Semantics
from rdflib import XSD, Graph, Literal, URIRef
from rdflib_turbo import Dataset

from .inference_observers import union_graph

SUBJECT, VALUE = URIRef("urn:s"), URIRef("urn:p")
ERROR = URIRef("http://www.daml.org/2002/03/agents/agent-ont#error")
REFUSED = [":a", "::", "%", "%zz", "%4", "//[x", "http://[", "http://]a"]
ACCEPTED = ["", "a", "a:b", "http://a/b", "%41", "a%zz", "a b", " :a", "http://[::1]/", "\u00e9"]
CORRECTED = ["?", "?x", "?x=1&y"]


def reported(graph):
    return any(graph.triples((None, ERROR, None)))


def native(text, mode):
    literal = Literal(text, datatype=XSD.anyURI).n3()
    data = Dataset().parse(data=f"{SUBJECT.n3()} {VALUE.n3()} {literal} .", format="turtle")
    return union_graph(data.infer(inference=mode))


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("text", REFUSED + ACCEPTED + CORRECTED)
def test_uri_references_are_reported_as_in_owlrl(text, mode):
    original = Graph()
    original.add((SUBJECT, VALUE, Literal(text, datatype=XSD.anyURI)))
    DeductiveClosure(OWLRL_Semantics).expand(original)
    assert reported(original) == (text not in ACCEPTED)
    assert reported(native(text, mode)) == (text in REFUSED)


@pytest.mark.parametrize("text", REFUSED)
def test_rdfs_closures_check_no_uri_references(text):
    assert not reported(native(text, "rdfs"))
