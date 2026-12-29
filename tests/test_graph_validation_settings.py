"""Scoped settings retain strict validation while capturing owner namespaces."""

import json

import pytest
from rdflib_turbo import Graph
from rdflib_turbo._namespaces import NamespaceBindings
from rdflib_turbo._native import SharedShapes
from rdflib_turbo._native import shacl as _native_shacl
from rdflib_turbo._validation import _bound_settings


def test_scoped_settings_capture_authoritative_namespace_pairs():
    result = json.loads(
        _bound_settings('{"inference":"rdfs"}', NamespaceBindings([("ex", "urn:data:")]))
    )
    assert result == {"inference": "rdfs", "data_namespaces": [["ex", "urn:data:"]]}


@pytest.mark.parametrize(
    "settings",
    [
        "[]",
        "null",
        "0",
        '{"data_namespaces":[]}',
        '{"inference":"rdfs","inference":"owlrl"}',
        '{"unknown":{"nested":true,"nested":false}}',
    ],
)
def test_scoped_settings_fail_without_accepting_pending_data(settings):
    source = Graph()
    program = SharedShapes(
        "",
        False,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )
    with pytest.raises(ValueError), source.transaction() as pending:
        pending.parse(data="<urn:s> <urn:p> <urn:o>.")
        with pending._validate_shared_shapes(program, settings, True):
            pytest.fail("Invalid scoped settings reached a report")
    assert len(source) == 0
    source.close()


@pytest.mark.parametrize("binding_failure", [False, True])
def test_diagnostic_namespace_binding_is_inside_graph_acceptance(binding_failure, monkeypatch):
    source = Graph().parse(
        data='<urn:s> <urn:p> "bad"^^<http://www.w3.org/2001/XMLSchema#integer>.'
    )
    program = SharedShapes(
        "",
        False,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )
    before = source.serialize(format="nt"), tuple(source.namespaces())
    error_namespace = "http://www.daml.org/2002/03/agents/agent-ont#"

    def reject_binding(*args, **kwargs):
        raise RuntimeError("synthetic diagnostic namespace binding failure")

    with monkeypatch.context() as patch:
        if binding_failure:
            patch.setattr(Graph, "bind", reject_binding)
        try:
            with source._validate_shared_shapes(program, '{"inference":"owlrl"}', True) as result:
                assert result[0]
                assert not any(
                    str(namespace) == error_namespace for _, namespace in source.namespaces()
                )
        except RuntimeError as failure:
            assert binding_failure and "synthetic diagnostic namespace binding failure" in str(
                failure
            )
        else:
            assert not binding_failure
    if binding_failure:
        assert (source.serialize(format="nt"), tuple(source.namespaces())) == before
    else:
        assert any(
            prefix == "err" and str(namespace) == error_namespace
            for prefix, namespace in source.namespaces()
        )
    source.close()


def test_a_binding_during_inplace_validation_stays(monkeypatch):
    source = Graph().parse(
        data='<urn:s> <urn:p> "bad"^^<http://www.w3.org/2001/XMLSchema#integer>.'
    )
    program = SharedShapes(
        "",
        False,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )
    before = source.serialize(format="nt")
    original_bind = Graph.bind

    def reentrant_bind(graph, prefix, namespace, *args, **kwargs):
        if str(namespace) == "http://www.daml.org/2002/03/agents/agent-ont#":
            original_bind(source, "callback", "urn:callback:")
        return original_bind(graph, prefix, namespace, *args, **kwargs)

    monkeypatch.setattr(Graph, "bind", reentrant_bind)
    with source._validate_shared_shapes(program, '{"inference":"owlrl"}', True):
        pass
    assert source.serialize(format="nt") != before
    names = dict(source.namespaces())
    assert str(names["callback"]) == "urn:callback:"
    assert str(names["err"]) == "http://www.daml.org/2002/03/agents/agent-ont#"
    source.close()


@pytest.mark.parametrize("inplace", (False, True))
def test_a_report_has_the_prefixes_of_the_start(inplace):
    source = Graph().parse(data="@prefix ex: <urn:ex:> . ex:s ex:p ex:o .", format="turtle")
    shapes = Graph().parse(
        data="""@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <urn:ex:> .
        ex:S a sh:NodeShape ; sh:targetSubjectsOf ex:p ;
            sh:property [ sh:path ex:p ; sh:nodeKind sh:Literal ] .""",
        format="turtle",
    )
    program = SharedShapes(
        shapes.serialize(format="nt"),
        False,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )

    def text(change=lambda: None):
        with source._validate_shared_shapes(program, "{}", inplace) as result:
            change()
            assert result[0] is False
            return result[2]

    def rename():
        source.bind("late", "urn:late:")
        source.bind("ex", "urn:else:", replace=True)

    before = text()
    assert text(rename) == before
    names = {prefix: str(namespace) for prefix, namespace in source.namespaces()}
    assert (names["late"], names["ex"]) == ("urn:late:", "urn:else:")
    assert text() != before  # The report does show the prefixes.
    source.close()
