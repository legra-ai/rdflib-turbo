"""JSON-LD with a context in another document reads as with the same context inline."""

import json
import logging
import re

import pytest
from rdflib import RDF, plugin
from rdflib import Graph as RDFLibGraph
from rdflib.compare import isomorphic
from rdflib.parser import Parser
from rdflib.term import URIRef
from rdflib_turbo import Dataset, DirectionalLiteral, Graph
from rdflib_turbo._parsing import references_remote_context

X = {"@value": "x"}
AR = {**X, "@language": "ar"}
P = {"@id": "urn:p"}
# A context, and what a node has.
CASES = (
    ({"p": P}, {"p": {**AR, "@direction": "rtl"}}),
    ({"p": P}, {"p": [{**AR, "@direction": "ltr"}, AR, X, "y", 1, True]}),
    ({"p": P}, {"p": {"@list": [{**AR, "@direction": "ltr"}, AR]}}),
    ({"p": P, "@language": "ar", "@direction": "rtl"}, {"p": ["y", AR, X, 1], "urn:q": "y"}),
    ({"p": {**P, "@language": "ar", "@direction": "rtl"}}, {"p": "y", "urn:p": "y"}),
    ({"p": {**P, "@direction": None}, "@language": "ar", "@direction": "rtl"}, {"p": "y"}),
    ({"p": {**P, "@container": "@language", "@direction": "rtl"}}, {"p": {"ar": ["y", "z"]}}),
    ({"p": {**P, "@container": "@list", "@direction": "rtl"}, "@language": "ar"}, {"p": ["y"]}),
    ({"p": P, "dir": "@direction"}, {"p": {**AR, "dir": "rtl"}}),
    (
        {"p": P, "T": {"@id": "urn:T", "@context": {"@direction": "rtl"}}, "@language": "ar"},
        {"@type": "T", "p": ["y", AR]},
    ),
    (
        {"p": {**P, "@context": {"@direction": "ltr"}}, "@language": "ar"},
        {"p": {"urn:q": "y"}, "urn:q": "y"},
    ),
    # A term without a type for its values. Its own language and direction count as little as
    # with any other "@type", so these are the default ones.
    ({"p": {**P, "@type": "@none"}, "@language": "ar"}, {"p": ["y", AR, X, 1, True]}),
    ({"p": {**P, "@type": "@none"}, "@language": "ar", "@direction": "rtl"}, {"p": ["y", X, 1]}),
    (
        {
            "p": {**P, "@type": "@none", "@language": "nl", "@direction": "ltr"},
            "@language": "ar",
            "@direction": "rtl",
        },
        {"p": ["y", {"@list": ["z", 1]}]},
    ),
    ({"p": {**P, "@type": "@none", "@language": None}, "@language": "ar"}, {"p": "y"}),
    ({"p": {**P, "@type": "@none", "@language": "nl", "@direction": "ltr"}}, {"p": "y"}),
    ({"p": {**P, "@type": "@none", "@container": "@list"}, "@language": "ar"}, {"p": ["y"]}),
    (
        {"p": P, "@direction": "rtl", "@language": "ar"},
        {
            "urn:o": {"@context": {"@direction": None}, "p": "y"},
            "urn:n": {"@context": None, "urn:p": "y"},
        },
    ),
)


def documents(tmp_path, context, members):
    (tmp_path / "context.jsonld").write_text(json.dumps({"@context": context}))
    address = (tmp_path / "context.jsonld").as_uri()
    node = {"@id": "urn:s", **members}
    remote = json.dumps({"@context": address, **node})
    assert references_remote_context(remote)
    return (
        json.dumps({"@context": context, **node}),
        remote,
        json.dumps({"@context": [address], **node}),
    )


@pytest.mark.parametrize("cls", (Graph, Dataset))
@pytest.mark.parametrize(("context", "members"), CASES)
def test_directions_are_read_as_inline(cls, context, members, tmp_path):
    inline, *remote = (
        cls().parse(data=text, format="json-ld") for text in documents(tmp_path, context, members)
    )
    assert len(inline) > 0
    for data in remote:
        if cls is Dataset:
            assert isomorphic(data.default_graph, inline.default_graph)
        else:
            assert isomorphic(data, inline)
        assert data.first_rdf12_terms()[0] == inline.first_rdf12_terms()[0] or len(inline) > 1


@pytest.mark.parametrize("name", ("langString", "dirLangString"))
@pytest.mark.parametrize("cls", (Graph, Dataset))
def test_a_value_that_needs_a_language_is_refused(cls, name, tmp_path):
    for text in documents(tmp_path, {"p": P}, {"q": 1, "p": [1, {**X, "@type": f"{RDF}{name}"}]}):
        data = cls()
        with pytest.raises(ValueError, match=f'the value "x" has the datatype .*{name}'):
            data.parse(data=text, format="json-ld")
        assert len(data) == 0


@pytest.mark.parametrize("direction", ("up", None, 3))
def test_a_wrong_direction_is_refused(direction, tmp_path):
    for text in documents(tmp_path, {"p": P}, {"p": {**AR, "@direction": direction}}):
        with pytest.raises(
            ValueError, match="JSON-LD processing failed: invalid base direction: @direction"
        ):
            Graph().parse(data=text, format="json-ld")


@pytest.mark.parametrize(
    ("context", "value", "message"),
    (
        ({"p": P, "@direction": "up", "@language": "ar"}, "x", "invalid base direction: up"),
        (
            {"p": P},
            {**X, "@type": "urn:t", "@direction": "rtl"},
            "invalid value object: @type with",
        ),
    ),
)
def test_other_errors_are_those_of_an_inline_context(context, value, message, tmp_path):
    for text in documents(tmp_path, context, {"p": value}):
        with pytest.raises(ValueError, match=message):
            Graph().parse(data=text, format="json-ld")


def test_the_direction_of_a_number_is_told_if_its_value_names_it(caplog, tmp_path):
    context = {"p": P, "q": {"@id": "urn:q", "@direction": "rtl"}}
    members = {"p": [{"@value": 1, "@direction": "rtl"}, {"@value": True, "@direction": "ltr"}]}
    logged = []
    for text in documents(tmp_path, context, {**members, "q": 2}):
        caplog.clear()
        assert len(Graph().parse(data=text, format="json-ld")) == 3
        logged.append(without_places(caplog.records))
    assert logged[0] == logged[1] == logged[2]
    assert len(logged[1]) == 2


def without_places(records):
    return sorted(re.sub(r" at line \d+, byte \d+", "", record.getMessage()) for record in records)


def test_what_is_ignored_is_logged_once(caplog, tmp_path):
    members = {
        "p": [{**X, "@language": "a b"}, {**X, "@direction": "rtl"}, "y"],
        "q": {"a b": "y"},
        "urn:n": [{**X, "@direction": "rtl"}] * 7,
    }
    context = {"p": P, "q": {"@id": "urn:q", "@container": "@language"}}
    logged = []
    for text in documents(tmp_path, context, members):
        caplog.clear()
        text = text.replace('"p": [', '"p": 1, "p": [')
        graph = Graph().parse(data=text, format="json-ld")
        assert {str(term) for term in graph.objects()} == {"x", "y"}
        assert not any(isinstance(term, DirectionalLiteral) for term in graph.objects())
        logged.append(without_places(caplog.records))
    # The native reader is built with the package.
    for messages in logged[1:]:
        assert messages == [
            "3 more JSON-LD directions are ignored",
            *['JSON-LD direction "rtl" is ignored: its value has no language'] * 5,
            *['JSON-LD language "a b" is ignored: it is no language tag, and its value is left out']
            * 2,
            'JSON-LD member "p" is ignored: its object has it again, and the last counts',
        ]
    assert logged[0] == logged[1]


def test_options_read_the_same_terms(caplog):
    text = json.dumps(
        {"@id": "urn:s", "p": [{**AR, "@direction": "rtl"}, {**X, "@direction": "ltr"}]}
    )
    graph = Graph().parse(data=text, format="json-ld", context={"p": P})
    assert graph.first_rdf12_terms() == ('"x"@ar--rtl', None)
    assert len(caplog.records) == 1


def test_warnings_wait_for_no_commit_in_your_transaction(caplog, tmp_path):
    graph = Graph()
    for text in documents(tmp_path, {"p": P}, {"p": {**X, "@language": "a b"}, "urn:q": 1}):
        caplog.clear()
        with graph.transaction() as staged:
            staged.parse(data=text, format="json-ld")
            assert len(caplog.records) == 1
        assert len(graph) == 1


def test_a_log_handler_can_use_the_graph(tmp_path, caplog):
    graph = Graph()
    seen = []

    class Handler(logging.Handler):
        def emit(self, record):
            seen.append(len(graph))

    logger = logging.getLogger("rdflib_turbo")
    handler = Handler()
    logger.addHandler(handler)
    try:
        for text in documents(tmp_path, {"p": P}, {"p": {**X, "@language": "a b"}, "urn:q": 1}):
            graph.parse(data=text, format="json-ld")
    finally:
        logger.removeHandler(handler)
    assert seen == [1, 1, 1]


def test_absent_values_are_no_loss(caplog, tmp_path):
    context = {"p": P, "q": {"@id": "urn:q", "@container": "@language"}}
    members = {"p": [None, {"@value": None}, {"@value": None, "@language": "a b"}, 1]}
    for text in documents(tmp_path, context, {**members, "q": {"ar": None}}):
        assert len(Graph().parse(data=text, format="json-ld")) == 1
    assert not caplog.records


# The second one is still registered for RDFLib's parser.
@pytest.mark.parametrize("format", ("json-ld", "application/ld+json"))
def test_your_own_parser_still_reads(format, caplog, monkeypatch, tmp_path):
    monkeypatch.setattr(plugin, "_plugins", dict(plugin._plugins))
    plugin.register("json-ld", Parser, __name__, "Own")
    _, text, _ = documents(tmp_path, {"p": P}, {"p": {**X, "@language": "a b"}})
    assert set(Graph().parse(data=text, format=format)) == {Own.statement}
    assert not caplog.records


class Own(Parser):
    statement = (URIRef("urn:own"),) * 3

    def parse(self, source, sink, **options):
        sink.add(self.statement)


def test_rdflib_itself_stays_the_same(tmp_path):
    _, text, _ = documents(tmp_path, {"p": P}, {"p": {**AR, "@direction": "rtl"}})
    [term] = RDFLibGraph().parse(data=text, format="json-ld").objects()
    assert not isinstance(term, DirectionalLiteral)
