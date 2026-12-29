"""A component with several validators, as in newer versions of DASH (SHACL 1.0, section 6.2.3)."""

import pyshacl_turbo
import pytest
from rdflib import Graph, Literal
from rdflib.namespace import SH

DATA = "@prefix ex: <http://example.org/> . ex:a ex:v 1 ."
# Newer versions of DASH declare many validators in JavaScript and in SPARQL.
SHAPES = """
@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
ex:S sh:targetNode ex:a ; ex:min 1 ; {shape} .
ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:min ] ;
  sh:{role} [ sh:jsFunctionName "validate" ],
    [ a sh:SPARQL{kind}Validator ; sh:message "SPARQL" ; sh:{query} ] .
ex:unused a sh:ConstraintComponent ; sh:parameter [ sh:path ex:other ] ;
  sh:validator [ sh:jsFunctionName "validate" ],
    [ a sh:SPARQLAskValidator ; sh:ask "ASK {{}}" ] .
"""
SELECT = 'select "SELECT $this WHERE { $this ?p ?o }"'


@pytest.mark.parametrize("advanced", [False, True])
@pytest.mark.parametrize(
    ("shape", "role", "kind", "query"),
    [
        ("a sh:NodeShape", "validator", "Ask", 'ask "ASK { FILTER ($value = $min) }"'),
        ("a sh:NodeShape", "nodeValidator", "Select", SELECT),
        ("a sh:PropertyShape ; sh:path ex:v", "propertyValidator", "Select", SELECT),
    ],
)
def test_the_validator_in_sparql_is_used(shape, role, kind, query, advanced):
    shapes = SHAPES.replace("{{}}", "{}")
    for name, value in {"shape": shape, "role": role, "kind": kind, "query": query}.items():
        shapes = shapes.replace(f"{{{name}}}", value)
    conforms, report, _ = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=advanced,
    )
    assert conforms is False
    assert list(report.objects(None, SH.resultMessage)) == [Literal("SPARQL")]
