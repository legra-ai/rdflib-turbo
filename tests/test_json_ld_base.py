"""A `@base` that is no IRI is an error: without it relative IRIs would be lost."""

import pytest
import rdflib
from rdflib import URIRef
from rdflib_turbo import Dataset, Graph

GOOD = '{"@id":"http://e.org/s","http://e.org/p":"kept"}'
NODE = '"@id":"x","http://e.org/p":"v"'
DOCUMENTS = {
    "used": f'{{"@context":{{"@base":"http://e.org/a b/"}},{NODE}}}',
    "not used": '{"@context":{"@base":"http://e.org/{x}/"},"@id":"http://e.org/s"}',
    "relative": f'{{"@context":{{"@base":"a b"}},{NODE}}}',
    "in a node inside": '{"@id":"http://e.org/s","http://e.org/p":'
    f'{{"@context":{{"@base":"http://e.org/%zz"}},{NODE}}}}}',
    "after statements": f'[{GOOD},{{"@context":{{"@base":"http://e.org/a b/"}},{NODE}}}]',
    "after many statements": f"[{','.join([GOOD] * 2_000)},"
    f'{{"@context":{{"@base":"http://e.org/a b/"}},{NODE}}}]',
    "among many losses": f"[{','.join(['1'] * 5_000)},"
    f'{{"@context":{{"@base":"http://e.org/a b/"}},{NODE}}}]',
    "scoped": '{"@context":{"t":{"@id":"http://e.org/t",'
    '"@context":{"@base":"http://e.org/a b/"}}},'
    f'"@id":"http://e.org/s","t":{{{NODE}}}}}',
}


@pytest.mark.parametrize("kind", (Graph, Dataset))
@pytest.mark.parametrize("name", DOCUMENTS)
def test_an_invalid_base_is_refused_and_nothing_is_stored(kind, name):
    graph = kind()
    graph.add((URIRef("urn:s"), URIRef("urn:p"), URIRef("urn:o")))
    with pytest.raises(ValueError, match=r"at line 1, byte \d+: .*invalid (@base|base IRI)"):
        graph.parse(data=DOCUMENTS[name], format="json-ld")
    assert len(graph) == 1


@pytest.mark.parametrize("base", ("http://e.org/d/", "../up/", "", "http://e.org/é/"))
def test_a_valid_base_is_used(base):
    document = f'{{"@context":{{"@base":"{base}"}},{NODE}}}'
    graph = Graph().parse(data=document, format="json-ld", publicID="http://b.example/a/c")
    expected = rdflib.Graph().parse(
        data=document, format="json-ld", publicID="http://b.example/a/c"
    )
    assert set(graph) == set(expected)
    assert len(graph) == 1


def test_other_data_that_json_ld_leaves_out_is_no_error():
    document = f'["free",{{"@value":1}},{{"@id":"a b","urn:p":1}},{{"name":"x"}},{GOOD}]'
    assert len(Graph().parse(data=document, format="json-ld")) == 1


def test_a_graph_of_the_caller_gets_what_rdflib_reads():
    # ADR 0071: RDFLib's own parser fills it, and uses the base as it is.
    class Own(Graph):
        def add(self, triple):
            return super().add(triple)

    document = f'[{GOOD},{{"@context":{{"@base":"http://e.org/{{x}}/"}},{NODE}}}]'
    graph = Own().parse(data=document, format="json-ld")
    assert set(graph) == set(rdflib.Graph().parse(data=document, format="json-ld"))
    assert len(graph) == 2
