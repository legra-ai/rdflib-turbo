"""Of a repeated JSON-LD member the last one counts, as in RDFLib."""

import pytest
import rdflib
from rdflib_turbo import Dataset, Graph

DOCUMENTS = {
    "@id": '{"@id":"urn:a","@id":"urn:b","urn:p":1}',
    "@type": '{"@id":"urn:s","@type":"urn:A","@type":"urn:B"}',
    "@value": '{"@id":"urn:s","urn:p":{"@value":"a","@value":"b"}}',
    "@language": '{"@id":"urn:s","urn:p":{"@value":"a","@language":"en","@language":"de"}}',
    "@context": '{"@context":{"p":"urn:a"},"@context":{"p":"urn:b"},"@id":"urn:s","p":1}',
    "@graph": '{"@graph":[{"@id":"urn:s","urn:p":1}],"@graph":[{"@id":"urn:s","urn:p":2}]}',
    "property": '{"@id":"urn:s","urn:p":1,"urn:p":2}',
    "term": '{"@context":{"p":"urn:a","p":"urn:b"},"@id":"urn:s","p":1}',
}


@pytest.mark.parametrize("name", DOCUMENTS)
def test_the_last_repeated_member_counts(name):
    expected = rdflib.Graph().parse(data=DOCUMENTS[name], format="json-ld")
    assert len(expected) == 1
    assert set(Graph().parse(data=DOCUMENTS[name], format="json-ld")) == set(expected)
    dataset = Dataset().parse(data=DOCUMENTS[name], format="json-ld")
    assert {quad[:3] for quad in dataset.quads()} == set(expected)
