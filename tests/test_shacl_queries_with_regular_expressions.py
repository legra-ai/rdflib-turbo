"""REGEX and REPLACE in each place where shapes keep a query.

The engine replaces both functions when it compiles a query. A query that it compiled twice
lost them, so the query of a target type found no nodes and the data conformed.
"""

import pyshacl
import pyshacl_turbo
import pytest
from rdflib import SH, URIRef

PREFIXES = """
@prefix : <http://e/> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"""
DATA = PREFIXES + ":a a :C ; :v 'abca' . :b a :C ; :v 'xyz' ."
SHAPE = ":S a sh:NodeShape ; sh:targetClass :C ;"
MISSING = "sh:property [ sh:path :none ; sh:minCount 1 ]"
MADE = ":M a sh:NodeShape ; sh:targetNode :g ; sh:property [ sh:path :made ; sh:maxCount 0 ] ."
COMPONENT = ":K a sh:ConstraintComponent ; sh:parameter [ sh:path :q ] ;"
FUNCTION = """:h a sh:SPARQLFunction ; sh:parameter [ sh:path :x ; sh:order 1 ] ;
    sh:returnType xsd:boolean ;"""
CALL = 'sh:sparql [ sh:select "SELECT $this { FILTER(<http://e/h>($this)) }" ] .'

# Each finds something for :a only. TEST(x) becomes a test of the text of x.
PLACES = {
    "constraint": f'{SHAPE} sh:sparql [ sh:select "SELECT $this {{ FILTER(TEST($this)) }}" ] .',
    "subquery": f"""{SHAPE} sh:sparql [ sh:select
        "SELECT $this {{ {{ SELECT $this {{ $this a <http://e/C> FILTER(TEST($this)) }} }} }}" ] .""",
    "ask validator": f"""{SHAPE} :q 1 . {COMPONENT}
        sh:validator [ a sh:SPARQLAskValidator ; sh:ask "ASK {{ FILTER(!TEST($value)) }}" ] .""",
    "node validator": f"""{SHAPE} :q 1 . {COMPONENT} sh:nodeValidator [
        a sh:SPARQLSelectValidator ; sh:select "SELECT $this {{ FILTER(TEST($this)) }}" ] .""",
    "property validator": f"""{SHAPE} sh:property [ sh:path :v ; :q 1 ] . {COMPONENT}
        sh:propertyValidator [ a sh:SPARQLSelectValidator ;
            sh:select "SELECT $this ?value {{ $this $PATH ?value FILTER(TEST(?value)) }}" ] .""",
    "target": f""":S a sh:NodeShape ; {MISSING} ; sh:target [ a sh:SPARQLTarget ;
        sh:select "SELECT ?this {{ ?this a <http://e/C> FILTER(TEST(?this)) }}" ] .""",
    "target type": f""":T a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
        sh:parameter [ sh:path :k ] ;
        sh:select "SELECT ?this {{ ?this a $k FILTER(TEST(?this)) }}" .
        :S a sh:NodeShape ; {MISSING} ; sh:target [ a :T ; :k :C ] .""",
    "rule": f"""{SHAPE} sh:rule [ a sh:SPARQLRule ; sh:construct
        "CONSTRUCT {{ <http://e/g> <http://e/made> 1 }} {{ FILTER(TEST($this)) }}" ] . {MADE}""",
    "condition": f""":N a sh:NodeShape ;
        sh:sparql [ sh:select "SELECT $this {{ FILTER(!TEST($this)) }}" ] .
        {SHAPE} sh:rule [ a sh:TripleRule ; sh:condition :N ;
            sh:subject :g ; sh:predicate :made ; sh:object 1 ] . {MADE}""",
    "select function": f'{FUNCTION} sh:select "SELECT (TEST($x) AS ?r) {{}}" . {SHAPE} {CALL}',
    "ask function": f'{FUNCTION} sh:ask "ASK {{ FILTER(TEST($x)) }}" . {SHAPE} {CALL}',
    "function in an expression": f"""{FUNCTION} sh:select "SELECT (!TEST($x) AS ?r) {{}}" .
        {SHAPE} sh:expression [ :h ( sh:this ) ] .""",
}
TESTS = {
    "REGEX": lambda term: f"REGEX(STR({term}), 'a$')",
    "REPLACE": lambda term: f"(REPLACE(STR({term}), 'a$', '+') != STR({term}))",
}


@pytest.mark.parametrize("package", [pyshacl, pyshacl_turbo], ids=["pyshacl", "turbo"])
@pytest.mark.parametrize("test", TESTS.values(), ids=TESTS)
@pytest.mark.parametrize("place", PLACES)
def test_a_query_in_shapes_can_use_regular_expressions(place, test, package):
    shapes = PLACES[place]
    for term in ("$this", "?this", "$value", "?value", "$x"):
        shapes = shapes.replace(f"TEST({term})", test(term))
    conforms, report, _ = package.validate(
        DATA,
        shacl_graph=PREFIXES + shapes,
        data_graph_format="turtle",
        shacl_graph_format="turtle",
        advanced=True,
    )
    assert not conforms
    node = URIRef("http://e/g" if place in ("rule", "condition") else "http://e/a")
    assert set(report.objects(None, SH.focusNode)) == {node}
