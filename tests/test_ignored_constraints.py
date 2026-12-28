"""A constraint that SHACL tells us to ignore is named in the log, not in the report."""

import logging

import pyshacl_turbo
import pytest
import rdflib
import rdflib_turbo
from rdflib.compare import isomorphic

LOGGER = "rdflib_turbo.shacl"
# The only validator is for node shapes, and ex:S is a property shape with two values.
SHAPES = """
@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
ex:S a sh:PropertyShape ; sh:targetNode ex:a, ex:b ; sh:path ex:v ; sh:maxCount 1 ; {use} .
ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ;
  sh:nodeValidator [ a sh:SPARQLSelectValidator ;
    sh:select "SELECT $this WHERE { $this ?p ?o }" ] .
"""
USED = SHAPES.replace("{use}", "ex:min 1, 2")
UNUSED = SHAPES.replace("{use}", "sh:order 1")
DEACTIVATED = SHAPES.replace("{use}", "ex:min 1 ; sh:deactivated true")
DATA = "@prefix ex: <http://example.org/> . ex:a ex:v 1, 2 . ex:b ex:v 1 ."


def text(source):
    return source


def original(source):
    return rdflib.Graph().parse(data=source, format="turtle")


def turbo(source):
    return rdflib_turbo.Graph().parse(data=source, format="turtle")


def dataset(source):
    graph = rdflib_turbo.Dataset(default_union=True)
    graph.parse(data=source, format="turtle")
    return graph


def validate(shapes, read=text, **options):
    return pyshacl_turbo.validate(
        read(DATA),
        shacl_graph=read(shapes),
        data_graph_format="turtle",
        shacl_graph_format="turtle",
        **options,
    )


def warnings(caplog):
    return [record for record in caplog.records if record.name == LOGGER]


@pytest.mark.parametrize("options", [{}, {"use_shapes": ["http://example.org/S"]}])
@pytest.mark.parametrize("read", [text, original, turbo, dataset])
def test_the_log_names_shape_and_component_once(caplog, read, options):
    validate(USED, read, **options)
    (warning,) = warnings(caplog)
    assert warning.levelno == logging.WARNING
    assert "<http://example.org/S>" in warning.getMessage()
    assert "<http://example.org/C>" in warning.getMessage()


@pytest.mark.parametrize("read", [text, original, turbo, dataset])
@pytest.mark.parametrize("shapes", [UNUSED, DEACTIVATED])
def test_nothing_is_logged_when_nothing_is_ignored(caplog, shapes, read):
    validate(shapes, read)
    assert not warnings(caplog)


def test_the_report_does_not_change():
    conforms, report, description = validate(USED)
    expected = validate(UNUSED)
    assert conforms is expected[0] is False
    assert isomorphic(report, expected[1])
    assert "ignored" not in description


def test_every_compilation_warns_and_validation_does_not(caplog):
    for _ in range(2):
        caplog.clear()
        shapes = pyshacl_turbo.compile_shapes(original(USED))
        assert len(warnings(caplog)) == 1
        for _ in range(2):
            shapes.validate(original(DATA))
        assert len(warnings(caplog)) == 1


def test_a_failing_log_handler_does_not_stop_the_validation():
    class Failing(logging.Handler):
        def emit(self, record):
            raise OSError("the log is full")

    logger, handler = logging.getLogger(LOGGER), Failing()
    logger.addHandler(handler)
    try:
        assert validate(USED)[0] is False
    finally:
        logger.removeHandler(handler)
