"""A JSON-LD term without a valid IRI is ignored, and said so in the log."""

import logging

import pytest
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Graph, Store

BAD = {
    "relative": '"x"',
    "relative @id": '{"@id":"a/b"}',
    "invalid": '"http://e.org/a b"',
    "invalid @id": '{"@id":"http://e.org/{x}"}',
    "no IRI": '{"@type":"@id"}',
}
KEPT = (URIRef("urn:s"), URIRef("urn:p"), Literal("v"))


def document(term, use='"t":"dropped",'):
    return f'{{"@context":{{"t":{term},"p":"urn:p"}},"@id":"urn:s",{use}"p":"v"}}'


@pytest.mark.parametrize("kind", (Graph, Dataset))
@pytest.mark.parametrize("use", ('"t":"dropped",', ""), ids=("used", "not used"))
@pytest.mark.parametrize("term", BAD)
def test_the_rest_of_the_document_is_read(kind, term, use, caplog):
    graph = kind().parse(data=document(BAD[term], use), format="json-ld")
    assert [quad[:3] for quad in graph.triples((None, None, None))] == [KEPT]
    (record,) = caplog.records
    assert record.name == "rdflib_turbo"
    assert record.levelno == logging.WARNING
    assert 'JSON-LD term "t" at line 1, byte ' in record.getMessage()


def test_a_store_warns_as_well(caplog):
    with Store() as store:
        store.parse(data=document(BAD["relative"]), format="json-ld")
        with store.transaction() as transaction:
            transaction.parse(data=document(BAD["relative"]), format="json-ld")
    assert len(caplog.records) == 2


def test_only_a_few_terms_are_named(caplog):
    terms = ",".join(f'"t{n}":"x{n}"' for n in range(1_000))
    Graph().parse(data=f'{{"@context":{{{terms}}},"@id":"urn:s","urn:p":1}}', format="json-ld")
    messages = [record.getMessage() for record in caplog.records]
    assert len(messages) == 6
    assert messages[-1] == "995 more JSON-LD terms are ignored"


def test_nothing_is_logged_for_a_document_that_is_refused(caplog):
    with pytest.raises(ValueError, match="byte"):
        Graph().parse(data=document(BAD["relative"])[:-1], format="json-ld")
    assert not caplog.records


class Handler(logging.Handler):
    def __init__(self, action):
        super().__init__()
        self.action = action

    def handle(self, record):
        self.action()


def parsed_with(action, graph):
    handler = Handler(action)
    logger = logging.getLogger("rdflib_turbo")
    logger.addHandler(handler)
    try:
        graph.parse(data=document(BAD["relative"]), format="json-ld")
    finally:
        logger.removeHandler(handler)


@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_a_log_handler_cannot_break_the_parse(kind):
    def fail():
        raise RuntimeError("handler")

    graph = kind()
    parsed_with(fail, graph)
    assert len(graph) == 1


@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_a_log_handler_can_use_the_graph(kind):
    graph = kind()
    seen = []

    def use():
        seen.append(len(graph))
        graph.add((URIRef("urn:a"), URIRef("urn:b"), URIRef("urn:c")))

    parsed_with(use, graph)
    assert seen == [1]
    assert len(graph) == 2
