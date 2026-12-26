"""Terms of a JSON-LD context that serve as prefixes, as in RDFLib."""

import json

import pytest
import rdflib
import rdflib_turbo

# bounded: one entry for each way to define the prefix, with the name that uses it.
CONTEXTS = {
    "plain": ({"x": "urn:x#"}, "x:p"),
    "expanded definition": ({"x": {"@id": "urn:x#"}}, "x:p"),
    "typed definition": ({"x": {"@id": "urn:x#", "@type": "@id"}}, "x:p"),
    "name that ends in a delimiter": ({"x#": "urn:x#"}, "x#:p"),
    "name outside ASCII": ({"é": "urn:é#"}, "é:p"),
    "name in another script": ({"日本": "urn:j#"}, "日本:p"),
    "vocabulary beside its prefix": ({"x": "urn:x#", "@vocab": "x:v/"}, "p"),
}


@pytest.mark.parametrize("case", CONTEXTS)
def test_context_prefixes_match_rdflib(case):
    context, name = CONTEXTS[case]
    document = json.dumps({"@context": context, "@id": "urn:s", name: {"@value": "1"}})
    ours, theirs = rdflib_turbo.Graph(), rdflib.Graph()
    for graph in (ours, theirs):
        graph.parse(data=document, format="json-ld")

    def namespaces(graph):
        return {(prefix, str(iri)) for prefix, iri in graph.namespaces() if "urn:" in iri}

    assert set(ours) == set(theirs)
    assert namespaces(ours) == namespaces(theirs)
