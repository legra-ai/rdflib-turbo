"""Subqueries that use a variable with a given value, without returning it.

In a rule the variable is `$this`, in a target type and in a SPARQL function it is a parameter.
The SHACL 1.2 draft gives it its value in every basic graph pattern, so also in a subquery.
"""

import pyshacl_turbo
import pytest
from rdflib import Graph, URIRef
from rdflib.namespace import SH

DATA = "@prefix : <http://e/> . :a a :T ; :p 1, 2, 3 . :b a :T ; :p 1 ."
PREFIXES = """
@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<http://e/> sh:declare [ sh:prefix "" ; sh:namespace "http://e/"^^xsd:anyURI ] .
"""


def names(terms):
    return sorted(str(term).rpartition("/")[2] for term in terms)


def validate(shapes):
    _, report, text = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=PREFIXES + shapes, format="turtle"),
        advanced=True,
    )
    assert isinstance(report, Graph), text
    return names(report.objects(None, SH.focusNode))


@pytest.mark.parametrize(
    "where",
    [
        "{ SELECT ?n WHERE { $this :p ?n } } FILTER (?n > 2)",
        "{ SELECT DISTINCT ?n WHERE { $this :p ?n } ORDER BY DESC(?n) LIMIT 1 } FILTER (?n > 2)",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x } } FILTER (?n > 2)",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x } HAVING (COUNT(?x) > 2) }",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { ?s :p ?x } HAVING ($this = :a) }",
        "{ SELECT ?x WHERE { ?s :p ?x FILTER ($this = :a) } GROUP BY ?x }",
        "{ SELECT ?m WHERE { { SELECT (MAX(?x) AS ?m) WHERE { $this :p ?x } } } } FILTER (?m > 2)",
        "{ SELECT ?n WHERE { { $this :p ?n } UNION { $this :q ?n } } } FILTER (?n > 2)",
        "$this a :T FILTER EXISTS { { SELECT ?n WHERE { $this :p ?n } } FILTER (?n > 2) }",
        "$this a :T FILTER NOT EXISTS { SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x }"
        " HAVING (COUNT(?x) < 3) }",
    ],
)
def test_a_rule_only_finds_its_focus_node(where):
    shapes = f"""{PREFIXES} :S a sh:NodeShape ; sh:targetClass :T ;
        sh:rule [ a sh:SPARQLRule ; sh:prefixes <http://e/> ;
            sh:construct "CONSTRUCT {{ $this a :Busy }} WHERE {{ {where} }}" ] ."""
    inferred = pyshacl_turbo.shacl_rules(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=True,
    )
    assert names(inferred.subjects(None, URIRef("http://e/Busy"))) == ["a"]


@pytest.mark.parametrize(
    "where",
    [
        "{ SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max) } }",
        "{ SELECT ?this (COUNT(?x) AS ?n) WHERE { ?this :p ?x } GROUP BY ?this"
        " HAVING (COUNT(?x) > $max) }",
        "{ SELECT ?this WHERE { { SELECT ?this ?n WHERE { ?this :p ?n FILTER (?n > $max) } } } }",
        "?this a :T FILTER EXISTS { SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max) } }",
        "{ SELECT ?this WHERE { VALUES $max { 1 2 } ?this :p 3 } }",
        "?this :p 3 MINUS { SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max + 1) } }",
        "?this :p ?x { SELECT (MIN(?y) + $max AS ?m) WHERE { ?s :p ?y } } FILTER (?x = ?m)",
    ],
)
def test_a_target_type_finds_its_focus_nodes(where):
    shapes = f""":Above a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
            sh:prefixes <http://e/> ; sh:parameter [ sh:path :max ] ;
            sh:select "SELECT ?this WHERE {{ {where} }}" .
        :S a sh:NodeShape ; sh:target [ a :Above ; :max 2 ] ; sh:nodeKind sh:Literal ."""
    assert validate(shapes) == ["a"]


@pytest.mark.parametrize(
    "query",
    [
        'sh:select "SELECT ?n WHERE { { SELECT (COUNT(?x) AS ?n) WHERE { $node :p ?x } } }"',
        'sh:select "SELECT (MAX(?m) AS ?n) WHERE { { SELECT ?m WHERE { $node :p ?m } } }"',
    ],
)
def test_a_sparql_function_uses_its_argument(query):
    shapes = f""":count a sh:SPARQLFunction ; sh:prefixes <http://e/> ;
            sh:parameter [ sh:path :node ] ; sh:returnType xsd:integer ; {query} .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:count($this) > 2) }}" ] ."""
    assert validate(shapes) == ["a"]


@pytest.mark.parametrize(("arguments", "expected"), [("$this, 3", ["a"]), ("$this", ["a", "b"])])
def test_an_argument_that_is_left_out_is_an_ordinary_variable(arguments, expected):
    shapes = f""":has a sh:SPARQLFunction ; sh:prefixes <http://e/> ; sh:returnType xsd:boolean ;
            sh:parameter [ sh:path :node ; sh:order 1 ] ,
                [ sh:path :value ; sh:order 2 ; sh:optional true ] ;
            sh:ask "ASK {{ {{ SELECT ?p WHERE {{ $node ?p $value FILTER (?p = :p) }} }} }}" .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:has({arguments})) }}" ] ."""
    assert validate(shapes) == expected
