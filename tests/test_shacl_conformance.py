"""Native SHACL artifacts retain the provider's selected policy."""

import pytest
from rdflib_turbo import Graph, _native

CURRENT = " \tcurrent\n"


def program(profile=CURRENT):
    return _native.shacl.CompiledShapes(
        "<urn:shape> a <http://www.w3.org/ns/shacl#NodeShape> .",
        "turtle",
        None,
        False,
        False,
        [],
        _policy=_native.shacl._REGEX_POLICY,
        conformance=profile,
    )


def test_compiled_program_and_target_snapshot_capture_policy():
    compiled = program()
    snapshot = _native.shacl.TargetData("", "turtle", None, conformance=CURRENT)
    assert compiled.conformance_request == snapshot.conformance_request == CURRENT
    compiled.require_conformance("current")
    snapshot.require_conformance("current")
    assert compiled.targeting_index(snapshot, []) == ""
    assert compiled.focus_nodes("<urn:shape>", snapshot, False) == ""
    with pytest.raises(AttributeError):
        compiled.conformance_request = "current"


@pytest.mark.parametrize(
    "factory",
    [
        program,
        lambda profile: _native.shacl.TargetData(
            "invalid RDF", "turtle", None, conformance=profile
        ),
    ],
)
@pytest.mark.parametrize(
    "profile,error",
    [
        ("rdf=1.1", NotImplementedError),
        ("latest", ValueError),
        (None, TypeError),
    ],
)
def test_selection_precedes_parsing(factory, profile, error):
    with pytest.raises(error):
        factory(profile)


def test_native_graph_compiler_retains_owner_policy():
    graph = Graph(conformance=CURRENT)
    compiled, _ = graph._compile_shared_shapes(False)
    assert compiled.conformance_request == CURRENT
    shared = _native.SharedShapes.from_compiled(
        compiled, _comparison_policy=_native.shacl._VALUE_COMPARISON_POLICY
    )
    assert shared.conformance.requested == CURRENT
    shared.require_conformance("current")
    assert shared.shares_program(compiled)
