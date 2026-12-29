"""A value of sh:property about which the shapes graph says nothing.

Newer versions of DASH have one: dash:IncludedScript refers to a property shape of the vocabulary
TOSH. Such a statement must not make all other shapes unusable. As in pySHACL, validation fails only
if a node needs the shape with that statement.
"""

import logging

import pyshacl_turbo
import pytest
from rdflib import Graph
from rdflib.namespace import SH

PREFIXES = "@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> . "
DATA = PREFIXES + ":a a :T ; :p 1 ."
OTHER = " :Other a sh:NodeShape ; sh:targetClass :T ; sh:property [ sh:path :p ; sh:minCount 2 ] ."


def validate(shapes, **options):
    return pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=PREFIXES + shapes, format="turtle"),
        **options,
    )


def warnings(caplog):
    return [r.getMessage() for r in caplog.records if r.name == "rdflib_turbo.shacl"]


@pytest.mark.parametrize("options", [{}, {"advanced": True}, {"abort_on_first": True}])
@pytest.mark.parametrize(
    "shape",
    [
        ":S a sh:NodeShape ; sh:property :Missing .",
        ":S a sh:NodeShape ; sh:targetClass :None ; sh:property :Missing .",
        ":S a sh:PropertyShape ; sh:path :q ; sh:targetClass :T ; sh:property :Missing .",
    ],
)
def test_other_shapes_work_if_no_node_needs_it(caplog, shape, options):
    with caplog.at_level(logging.WARNING, logger="rdflib_turbo.shacl"):
        conforms, report, _ = validate(shape + OTHER, **options)
    assert not conforms
    assert len(list(report.objects(None, SH.result))) == 1
    [warning] = warnings(caplog)
    assert "<http://e/S>" in warning and "<http://e/Missing>" in warning


@pytest.mark.parametrize(
    "shape",
    [
        ":S a sh:NodeShape ; sh:targetClass :T ; sh:property :Missing .",
        ":S a sh:PropertyShape ; sh:path :p ; sh:targetClass :T ; sh:property :Missing .",
        ":R a sh:NodeShape ; sh:targetClass :T ; sh:node :S . :S sh:property :Missing .",
        ":R a sh:NodeShape ; sh:targetClass :T ; sh:not :S . :S sh:property :Missing .",
        ":S a sh:NodeShape ; sh:targetClass :T ; sh:property :Missing, [ sh:path :p ; sh:minCount 1 ] .",
    ],
)
def test_a_node_that_needs_it_is_an_error(shape):
    with pytest.raises(ValueError, match="says nothing") as error:
        validate(shape)
    text = str(error.value)
    assert "<http://e/S>" in text and "<http://e/Missing>" in text


def test_a_deactivated_shape_needs_nothing(caplog):
    with caplog.at_level(logging.WARNING, logger="rdflib_turbo.shacl"):
        conforms, _, _ = validate(
            ":S a sh:NodeShape ; sh:targetClass :T ; sh:deactivated true ; sh:property :Missing ."
        )
    assert conforms
    assert not warnings(caplog)


@pytest.mark.parametrize(
    "shape",
    [
        ':S a sh:NodeShape ; sh:property :M . :M <http://e/label> "M" .',
        ":S a sh:NodeShape ; sh:property :M . :M a sh:NodeShape .",
        ":S a sh:NodeShape ; sh:property [] .",
        ':S a sh:NodeShape ; sh:property "M" .',
    ],
)
def test_a_described_shape_without_a_path_is_still_refused(shape):
    with pytest.raises(ValueError, match="without sh:path"):
        validate(shape)
