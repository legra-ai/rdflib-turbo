"""A report describes a blank node of a dataset by its own graph, without inferred facts.

pySHACL writes inferred facts of a dataset to the graph ``urn:pyshacl:inference`` and an
ontology to ``urn:pyshacl:inoculation``. It describes a blank node from the graph that holds
it. The facts of a single graph are all in that graph, inferred ones included.

The expected texts are those of pySHACL 0.40.2.
"""

import re

import pytest
from pyshacl_turbo import validate
from rdflib import SH, URIRef
from rdflib_turbo import Dataset, Graph

PREFIXES = """@prefix ex: <urn:> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
DATA = PREFIXES + "[] a ex:Z ; ex:p ex:o ."
SCHEMA = PREFIXES + "ex:Z rdfs:subClassOf ex:A ."
SHAPES = PREFIXES + "ex:S a sh:NodeShape ; sh:targetClass ex:A ; sh:in () ."
WITHOUT_INFERENCE = "[ ex:p ex:o ; rdf:type ex:Z ]"


def _focus(data, **options):
    conforms, report, text = validate(data, shacl_graph=SHAPES, **options)
    assert not conforms
    assert len(list(report.objects(None, SH.result))) == 1
    return re.search(r"Focus Node: (.*)", text).group(1)


def _dataset(graph, *, default_union=True):
    dataset = Dataset(default_union=default_union)
    target = dataset.default_graph if graph is None else dataset.graph(graph)
    target.parse(data=DATA + SCHEMA.removeprefix(PREFIXES), format="turtle")
    return dataset


@pytest.mark.parametrize("inference", ["rdfs", "owlrl", "both"])
@pytest.mark.parametrize("inplace", [False, True])
@pytest.mark.parametrize("default_union", [False, True])
@pytest.mark.parametrize("graph", [None, URIRef("urn:g")])
def test_inferred_types_are_not_part_of_the_description(graph, default_union, inplace, inference):
    data = _dataset(graph, default_union=default_union)
    assert _focus(data, inference=inference, inplace=inplace) == WITHOUT_INFERENCE


@pytest.mark.parametrize("inplace", [False, True])
def test_other_graphs_are_not_part_of_the_description(inplace):
    data = _dataset(URIRef("urn:g"))
    node = next(data.subjects(URIRef("urn:p")))
    data.graph(URIRef("urn:h")).add((node, URIRef("urn:q"), URIRef("urn:o")))
    assert _focus(data, inference="rdfs", inplace=inplace) == WITHOUT_INFERENCE


@pytest.mark.parametrize("inplace", [False, True])
def test_with_the_schema_in_an_ontology(inplace):
    data = Dataset(default_union=True)
    data.graph(URIRef("urn:g")).parse(data=DATA, format="turtle")
    options = {"ont_graph": SCHEMA, "ont_graph_format": "turtle", "inplace": inplace}
    assert _focus(data, inference="rdfs", **options) == WITHOUT_INFERENCE


def test_a_single_graph_includes_inferred_types():
    data = Graph().parse(data=DATA + SCHEMA.removeprefix(PREFIXES), format="turtle")
    assert _focus(data, inference="rdfs") == "[ ex:p ex:o ; rdf:type ex:A, ex:Z, rdfs:Resource ]"
