"""A caller can select any RDF term as focus node of a native dataset, if it asks for that.

``focus_nodes`` has only IRIs, like pySHACL's option of that name. ``focus_terms`` also has
literals and blank nodes, as the records that reports use too:
``(kind, value, datatype, language)``. pySHACL's ``Shape.validate`` accepts those.
"""

import json

import pytest
from rdflib_turbo._native import NativeDataset, SharedShapes
from rdflib_turbo._native import shacl as _native_shacl

PREFIXES = """@prefix ex: <urn:> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
DATA = (
    PREFIXES
    + """ex:a ex:p "x", "x"@en, "01"^^ex:type, _:node, ex:i .
ex:p rdfs:range ex:Val .
"""
)
FOCUS_NODE = "http://www.w3.org/ns/shacl#focusNode"
PLAIN = (2, "x", None, None)
TAGGED = (2, "x", None, "en")
TYPED = (2, "01", "urn:type", None)
BLANK = (1, "node", None, None)
ABSENT = (2, "absent", None, None)


def _data():
    data = NativeDataset()
    data.load(DATA, "turtle", None, True)
    return data


def _program(shapes, advanced=False):
    return SharedShapes(
        PREFIXES + shapes,
        advanced,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )


def _reported(shapes, **settings):
    """The focus nodes in the report, IRIs as text."""
    _, (records, quads), _, _ = _program(shapes).validate(_data(), json.dumps(settings), False)
    found = [records[o] for _, p, o, _ in quads if records[p][1] == FOCUS_NODE]
    return {record[1] if record[0] == 0 else record for record in found}


@pytest.mark.parametrize("inference", ["none", "rdfs"])
@pytest.mark.parametrize(
    "node", [PLAIN, TAGGED, TYPED, BLANK, ABSENT, "urn:i", "urn:absent"], ids=str
)
def test_a_selected_shape_validates_any_given_term(node, inference):
    # The node needs no target, and doesn't have to be in the data.
    reported = _reported(
        "ex:S a sh:NodeShape ; sh:in () .",
        focus_terms=[node],
        use_shapes=["urn:S"],
        inference=inference,
    )
    assert reported == {node}


@pytest.mark.parametrize("target", ["sh:targetObjectsOf ex:p", "sh:targetClass ex:Val"])
@pytest.mark.parametrize(
    ("nodes", "expected"),
    [
        ([PLAIN], {PLAIN}),
        ([BLANK], {BLANK}),
        ([TAGGED, "urn:i"], {TAGGED, "urn:i"}),
        ([ABSENT, TYPED], {TYPED}),
        (["urn:absent"], set()),
        ([ABSENT], set()),
    ],
)
def test_without_selected_shapes_the_terms_limit_the_targets(nodes, expected, target):
    shapes = f"ex:S a sh:NodeShape ; {target} ; sh:in () ."
    assert _reported(shapes, focus_terms=nodes, inference="rdfs") == expected


def test_a_rule_runs_on_a_literal():
    shapes = """ex:S a sh:NodeShape ; sh:rule [ a sh:TripleRule ;
        sh:subject ex:found ; sh:predicate ex:value ; sh:object sh:this ] ."""
    data = _data()
    settings = {"focus_terms": [PLAIN], "use_shapes": ["urn:S"]}
    _program(shapes, advanced=True).expand(data, json.dumps(settings), True)
    assert '<urn:found> <urn:value> "x"' in data.dump("nquads")


@pytest.mark.parametrize(
    "node", [[], [2, "x"], [2, "x", None, None, None], [9, "x", None, None], {"value": "x"}, 1]
)
def test_anything_else_is_refused(node):
    with pytest.raises(ValueError):
        _reported("ex:S a sh:NodeShape ; sh:in () .", focus_terms=[node])


@pytest.mark.parametrize("name", ["focus_nodes", "use_shapes"])
@pytest.mark.parametrize("operation", ["validate", "expand"])
@pytest.mark.parametrize("node", [PLAIN, BLANK, (2, "urn:i", None, None)], ids=str)
def test_options_for_iris_refuse_other_terms(node, operation, name):
    # An older pyshacl-turbo sends these. Accepting them would turn an error into "conforms".
    program = _program("ex:S a sh:NodeShape ; sh:targetNode ex:i ; sh:in () .", advanced=True)
    with pytest.raises(ValueError, match="invalid type: sequence, expected a string"):
        getattr(program, operation)(_data(), json.dumps({name: [node]}), False)


def test_both_ways_to_select_are_added_up():
    reported = _reported(
        "ex:S a sh:NodeShape ; sh:in () .",
        focus_nodes=["urn:i"],
        focus_terms=[PLAIN],
        use_shapes=["urn:S"],
    )
    assert reported == {"urn:i", PLAIN}


def test_a_blank_node_shape_can_be_selected():
    shapes = "_:shape a sh:NodeShape ; sh:in () . ex:Other a sh:NodeShape ; sh:in () ."
    shape = (1, "shape", None, None)
    assert _reported(shapes, focus_nodes=["urn:i"], shape_terms=[shape]) == {"urn:i"}
