"""A rule with a condition or filter that is no shape stops; it added facts about every node."""

import importlib.util

import pyshacl_turbo
import pytest
from rdflib import Dataset, Graph, URIRef

PREFIXES = """
@prefix : <urn:x#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"""
DATA = ":a a :T . :b a :T ."
SHAPE = ":C a sh:NodeShape ."
RULES = {
    "triple": "a sh:TripleRule ; sh:subject sh:this ; sh:predicate :p ; sh:object :o",
    "sparql": 'a sh:SPARQLRule ; sh:construct "CONSTRUCT { $this <urn:x#p> <urn:x#o> } WHERE { }"',
}
CONDITION = "A SHACL Rule Condition must be an existing well-formed SHACL Shape"
FILTER = "The sh:filterShape .* is not a SHACL Shape"


def read(text):
    return Graph().parse(data=PREFIXES + text, format="turtle")


def with_condition(condition, rule=RULES["triple"]):
    return (
        f":S a sh:NodeShape ; sh:targetClass :T ; sh:rule [ {rule} ; sh:condition {condition} ] ."
    )


def with_filter(shape):
    return f""":S a sh:NodeShape ; sh:targetClass :T ; sh:rule [ a sh:TripleRule ;
        sh:subject sh:this ; sh:predicate :p ;
        sh:object [ sh:filterShape {shape} ; sh:nodes :o ] ] ."""


USES = {"condition": (with_condition, CONDITION), "filter": (with_filter, FILTER)}


def added(graph):
    triple = (None, URIRef("urn:x#p"), None)
    found = graph.quads((*triple, None)) if isinstance(graph, Dataset) else graph.triples(triple)
    return len(list(found))


def results(data, shapes, **options):
    """What the rule adds, with each of the two functions that apply rules."""
    changed = data()
    pyshacl_turbo.validate(changed, shacl_graph=shapes, advanced=True, inplace=True, **options)
    return added(changed), added(pyshacl_turbo.shacl_rules(data(), shacl_graph=shapes, **options))


@pytest.mark.parametrize("rule", RULES.values(), ids=RULES)
@pytest.mark.parametrize("condition", [":Nowhere", "[]", "()", "'text'"])
def test_an_unknown_condition_is_an_error(rule, condition):
    data, shapes = read(DATA), read(with_condition(condition, rule))
    before = set(data)
    with pytest.raises(RuntimeError, match=CONDITION):
        pyshacl_turbo.validate(data, shacl_graph=shapes, advanced=True, inplace=True)
    assert set(data) == before
    with pytest.raises(RuntimeError, match=CONDITION):
        pyshacl_turbo.shacl_rules(data, shacl_graph=shapes)


def test_an_unknown_filter_is_an_error_that_names_it():
    data, shapes = read(DATA), read(with_filter(":Nowhere"))
    for call in (
        lambda: pyshacl_turbo.validate(data, shacl_graph=shapes, advanced=True),
        lambda: pyshacl_turbo.shacl_rules(data, shacl_graph=shapes),
        lambda: pyshacl_turbo.validate(
            data,
            shacl_graph=read(""":S a sh:NodeShape ; sh:targetClass :T ;
                sh:expression [ sh:filterShape :Nowhere ; sh:nodes true ] ."""),
            advanced=True,
        ),
    ):
        with pytest.raises(RuntimeError, match="sh:filterShape <urn:x#Nowhere> is not a SHACL"):
            call()


@pytest.mark.skipif(
    importlib.util.find_spec("pyduktape2") is None, reason="pyduktape2 runs the JavaScript"
)
def test_a_rule_in_javascript_has_the_same_check(tmp_path):
    script = tmp_path / "add.js"
    script.write_text(
        'function add($this) { return [[$this, TermFactory.namedNode("urn:x#p"), $this]]; }'
    )
    rule = f"""a sh:JSRule ; sh:jsFunctionName "add" ;
        sh:jsLibrary [ sh:jsLibraryURL "{script.as_uri()}"^^xsd:anyURI ]"""
    with pytest.raises(RuntimeError, match=CONDITION):
        results(lambda: read(DATA), read(with_condition(":Nowhere", rule)), js=True)
    data = read(DATA)
    pyshacl_turbo.validate(
        data,
        shacl_graph=read(with_condition(":C", rule) + SHAPE),
        advanced=True,
        inplace=True,
        js=True,
    )
    assert added(data) == 2


@pytest.mark.parametrize("use", USES)
def test_a_shape_that_is_described_anywhere_in_the_shapes_graph_is_used(use, tmp_path):
    shapes, message = USES[use]
    rule = shapes(":C")
    imported = tmp_path / "shape.ttl"
    imported.write_text(PREFIXES + SHAPE)
    imports = f"<urn:x> a owl:Ontology ; owl:imports <{imported.as_uri()}> ."

    def data():
        return read(DATA)

    # Only the declaration, and only a constraint.
    assert results(data, read(rule + SHAPE)) == (2, 2)
    assert results(data, read(rule + ":C sh:nodeKind sh:IRI .")) == (2, 2)
    assert results(data, read(rule + imports), do_owl_imports=True) == (2, 2)
    assert results(lambda: read(DATA + rule + SHAPE), None) == (2, 2)
    named = Dataset()
    named.graph(URIRef("urn:g1")).parse(data=PREFIXES + rule, format="turtle")
    named.graph(URIRef("urn:g2")).parse(data=PREFIXES + SHAPE, format="turtle")
    assert results(data, named) == (2, 2)
    # pySHACL does not look for shapes in the data if it gets a shapes graph.
    with pytest.raises(RuntimeError, match=message):
        results(lambda: read(DATA + SHAPE), read(rule))
    with pytest.raises(RuntimeError, match=message):
        results(data, read(rule + imports))


@pytest.mark.parametrize("use", USES)
def test_only_rules_that_run_are_checked(use):
    shapes = read(USES[use][0](":Nowhere"))
    conforms, _, _ = pyshacl_turbo.validate(read(DATA), shacl_graph=shapes, advanced=False)
    assert conforms
    conforms, _, _ = pyshacl_turbo.validate(
        read(DATA), shacl_graph=shapes, advanced=True, focus_nodes=["urn:x#other"]
    )
    assert conforms
