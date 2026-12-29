"""A literal is never an instance of a class for ``sh:class``, whatever was inferred.

SHACL 1.0, section 4.1.1: "For each value node that is either a literal, or a non-literal
that is not a SHACL instance of $class in the data graph, there is a validation result".
Inference does say that a literal is one: ``ex:p rdfs:range ex:Val`` makes every value of
``ex:p`` an ``ex:Val``. That counts for targets, and not for ``sh:class``.

The expected results are those of pySHACL 0.40.2.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import SH
from rdflib_turbo import Dataset, Graph

PREFIXES = """@prefix ex: <urn:> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
DATA = """ex:a ex:p "x" ; ex:q ex:b ; ex:r ex:a . ex:b a ex:Val .
ex:p rdfs:range ex:Val . ex:Val rdfs:subClassOf ex:Super .
"""

# Shapes, and the component, focus node and value of each result.
CASES = {
    "property": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:class ex:Val ] .""",
        [("Class", "urn:a", "x")],
    ),
    "property, IRI": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:q ; sh:class ex:Val ] .""",
        [],
    ),
    "superclass": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:class ex:Super ] .""",
        [("Class", "urn:a", "x")],
    ),
    "two classes": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:class ex:Val, ex:Super ] .""",
        [("Class", "urn:a", "x"), ("Class", "urn:a", "x")],
    ),
    "focus is the literal": (
        """ex:S a sh:NodeShape ; sh:targetObjectsOf ex:p ; sh:class ex:Val .""",
        [("Class", "x", "x")],
    ),
    "targetClass finds the literal": (
        """ex:S a sh:NodeShape ; sh:targetClass ex:Val ; sh:nodeKind sh:IRI .""",
        [("NodeKind", "x", "x")],
    ),
    "targetClass and class": (
        """ex:S a sh:NodeShape ; sh:targetClass ex:Val ; sh:class ex:Val .""",
        [("Class", "x", "x")],
    ),
    "targetClass superclass": (
        """ex:S a sh:NodeShape ; sh:targetClass ex:Super ; sh:nodeKind sh:IRI .""",
        [("NodeKind", "x", "x")],
    ),
    "implicit class target": (
        """ex:Val a rdfs:Class, sh:NodeShape ; sh:nodeKind sh:IRI .""",
        [("NodeKind", "x", "x")],
    ),
    "path": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ( ex:r ex:p ) ; sh:class ex:Val ] .""",
        [("Class", "urn:a", "x")],
    ),
    "nested property": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:r ; sh:property [ sh:path ex:p ; sh:class ex:Val ] ] .""",
        [("Class", "urn:a", "x")],
    ),
    "node": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:node ex:T ] . ex:T a sh:NodeShape ; sh:class ex:Val .""",
        [("Node", "urn:a", "x")],
    ),
    "not": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:not [ sh:class ex:Val ] ] .""",
        [],
    ),
    "not, IRI": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:q ; sh:not [ sh:class ex:Val ] ] .""",
        [("Not", "urn:a", "urn:b")],
    ),
    "not around property": (
        """ex:S a sh:NodeShape ; sh:targetNode ex:a ; sh:not [ sh:property [ sh:path ex:p ; sh:class ex:Val ] ] .""",
        [],
    ),
    "not not": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:not [ sh:not [ sh:class ex:Val ] ] ] .""",
        [("Not", "urn:a", "x")],
    ),
    "or": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:or ( [ sh:class ex:Val ] [ sh:nodeKind sh:IRI ] ) ] .""",
        [("Or", "urn:a", "x")],
    ),
    "or, other branch": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:or ( [ sh:class ex:Val ] [ sh:nodeKind sh:Literal ] ) ] .""",
        [],
    ),
    "xone": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:xone ( [ sh:class ex:Val ] [ sh:nodeKind sh:Literal ] ) ] .""",
        [],
    ),
    "and": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:and ( [ sh:class ex:Val ] [ sh:nodeKind sh:Literal ] ) ] .""",
        [("And", "urn:a", "x")],
    ),
    "qualified min": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:qualifiedValueShape [ sh:class ex:Val ] ; sh:qualifiedMinCount 1 ] .""",
        [("QualifiedMinCount", "urn:a", None)],
    ),
    "qualified max": (
        """ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:qualifiedValueShape [ sh:class ex:Val ] ; sh:qualifiedMaxCount 0 ] .""",
        [],
    ),
}


def _load(kind, text=DATA):
    graph = kind()
    graph.parse(data=PREFIXES + text, format="turtle")
    return graph


def _results(report):
    def text(term):
        return None if term is None else str(term)

    return sorted(
        (
            str(report.value(result, SH.sourceConstraintComponent))
            .removeprefix(str(SH))
            .removesuffix("ConstraintComponent"),
            text(report.value(result, SH.focusNode)),
            text(report.value(result, SH.value)),
        )
        for result in report.objects(None, SH.result)
    )


@pytest.mark.parametrize("kind", [Graph, Dataset])
@pytest.mark.parametrize("inference", ["rdfs", "owlrl", "both"])
@pytest.mark.parametrize("name", CASES)
def test_inferred_type_of_a_literal(name, inference, kind):
    shapes, expected = CASES[name]
    conforms, report, _ = validate(_load(kind), shacl_graph=PREFIXES + shapes, inference=inference)
    assert _results(report) == expected
    assert conforms is (not expected)


def test_every_literal_is_reported_when_a_class_has_many_instances():
    # Past a number of values the engine reads all instances of the class at once.
    count = 300
    values = ", ".join(f'"{number}"' for number in range(count))
    data = _load(Graph, f"ex:a ex:p {values} . ex:p rdfs:range ex:Val .")
    shapes = "ex:S sh:targetNode ex:a ; sh:property [ sh:path ex:p ; sh:class ex:Val ] ."
    conforms, report, _ = validate(data, shacl_graph=PREFIXES + shapes, inference="rdfs")
    assert not conforms
    assert len(_results(report)) == count
