"""pySHACL `inference=` over RDF text runs the provider reasoner (ADR 0079 slice 3).

The standalone `shacl.infer` binding used to run a separate SPARQL CONSTRUCT
reasoner. Each case below compares its output with the closure pySHACL 0.40.2
itself computes: `CustomRDFSSemantics` for `rdfs` (owlrl's one-time literal
rules turned off), `OWLRL_Semantics` for `owlrl` and `CustomRDFSOWLRLSemantics`
for `both`. Only the reference's generalized statements (literal subjects,
non-IRI predicates) are left out, as pyshacl-turbo ADR 0021 requires.
"""

import owlrl
import pytest
from pyshacl.inference import CustomRDFSOWLRLSemantics, CustomRDFSSemantics
from rdflib import BNode, Dataset, Graph, Literal, URIRef
from rdflib.compare import isomorphic
from rdflib_turbo import _native

infer = _native.shacl.infer

REFERENCE_SEMANTICS = {
    "rdfs": CustomRDFSSemantics,
    "owlrl": owlrl.OWLRL_Semantics,
    "both": CustomRDFSOWLRLSemantics,
}

PREFIXES = """
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix : <urn:ex:> .
"""

DOCUMENTS = {
    "schema": """
        :Dog rdfs:subClassOf :Animal . :Animal rdfs:subClassOf :Agent .
        :owns rdfs:subPropertyOf :related ; rdfs:domain :Person ; rdfs:range :Animal .
        :alice :owns :rex . :rex a :Dog .
    """,
    # owlrl's RDFS one-time rules would copy these across equal literal values;
    # pySHACL's RDFS mode turns them off.
    "literal-values": """
        :a :count 0 ; :flag false ; :ratio 0.0 ; :name "x"@en ; :code "01"^^xsd:integer .
        :count rdfs:range xsd:integer .
    """,
    "owl-properties": """
        :hasParent owl:inverseOf :hasChild .
        :hasAncestor a owl:TransitiveProperty .
        :knows a owl:SymmetricProperty .
        :hasGrandparent owl:propertyChainAxiom ( :hasParent :hasParent ) .
        :hasParent rdfs:subPropertyOf :hasAncestor .
        :ann :hasParent :bob . :bob :hasParent :cid . :ann :knows :dan .
        :sameName owl:equivalentProperty :name .
        :ann :sameName "Ann" .
    """,
    "owl-classes": """
        :Parent owl:equivalentClass [ a owl:Restriction ;
            owl:onProperty :hasChild ; owl:someValuesFrom :Person ] .
        :Mother owl:intersectionOf ( :Parent :Woman ) .
        :Human owl:unionOf ( :Man :Woman ) .
        :Red owl:oneOf ( :ruby :cherry ) .
        :VegOnly owl:equivalentClass [ a owl:Restriction ;
            owl:onProperty :eats ; owl:allValuesFrom :Plant ] .
        :Danish owl:equivalentClass [ a owl:Restriction ;
            owl:onProperty :country ; owl:hasValue :dk ] .
        :eve :hasChild :fay ; a :Woman . :fay a :Person .
        :gus a :VegOnly ; :eats :kale . :hal :country :dk .
    """,
    "owl-equality": """
        :Person owl:hasKey ( :ssn ) .
        :p1 a :Person ; :ssn "1" . :p2 a :Person ; :ssn "1" .
        :Single a owl:Restriction ; owl:onProperty :spouse ; owl:maxCardinality 1 .
        :ivy a :Single ; :spouse :jo , :joseph .
        :jo :age 30 .
        :kim owl:sameAs :kimberly . :kimberly :likes :tea .
    """,
    "owl-diagnostics": """
        :Cat owl:disjointWith :Dog . :tom a :Cat , :Dog .
        :x owl:differentFrom :y . :x owl:sameAs :y .
    """,
}


def ordinary(graph):
    """The reference closure without generalized statements (pyshacl-turbo ADR 0021)."""
    result = Graph()
    for s, p, o in graph:
        if not isinstance(s, Literal) and isinstance(p, URIRef):
            result.add((s, p, o))
    return result


def reference_closure(document, mode):
    graph = Graph().parse(data=PREFIXES + document, format="turtle")
    owlrl.DeductiveClosure(REFERENCE_SEMANTICS[mode]).expand(graph)
    return ordinary(graph)


def turbo_closure(document, mode):
    return Graph().parse(data=infer(PREFIXES + document, "turtle", mode), format="nquads")


@pytest.mark.parametrize("mode", sorted(REFERENCE_SEMANTICS))
@pytest.mark.parametrize("name", sorted(DOCUMENTS))
def test_standalone_inference_matches_the_pyshacl_reference_closure(name, mode):
    expected = reference_closure(DOCUMENTS[name], mode)
    actual = turbo_closure(DOCUMENTS[name], mode)
    missing = {t for t in expected if t not in actual and not any(map(_blank, t))}
    extra = {t for t in actual if t not in expected and not any(map(_blank, t))}
    assert (missing, extra) == (set(), set())
    assert isomorphic(actual, expected)


def _blank(term):
    return isinstance(term, BNode)


def test_rdfs_mode_omits_owlrl_one_time_literal_rules():
    closed = turbo_closure(DOCUMENTS["literal-values"], "rdfs")
    a = URIRef("urn:ex:a")
    assert set(closed.objects(a, URIRef("urn:ex:count"))) == {Literal(0)}
    assert set(closed.objects(a, URIRef("urn:ex:flag"))) == {Literal(False)}
    assert not any(isinstance(s, Literal) for s in closed.subjects())


def test_destination_receives_only_new_statements_and_keeps_contexts():
    source = "<urn:g> { <urn:C> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:D> . <urn:s> a <urn:C> . }"
    dataset = Dataset()
    dataset.parse(data=infer(source, "trig", "rdfs", "urn:inferred"), format="nquads")
    original = dataset.graph(URIRef("urn:g"))
    inferred = dataset.graph(URIRef("urn:inferred"))
    typed = (URIRef("urn:s"), URIRef("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"))
    assert (*typed, URIRef("urn:D")) in inferred
    assert (*typed, URIRef("urn:D")) not in original
    assert (*typed, URIRef("urn:C")) in original
    assert (*typed, URIRef("urn:C")) not in inferred


def test_multi_graph_input_without_destination_closes_the_union_into_the_default_graph():
    source = "<urn:g> { <urn:C> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:D> . <urn:s> a <urn:C> . }"
    output = infer(source, "trig", "rdfs")
    assert "<urn:s> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <urn:D> .\n" in output
    assert "<urn:s> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <urn:D> <urn:g>" not in output


@pytest.mark.parametrize("mode", ["none", ""])
def test_disabled_modes_return_the_input(mode):
    source = (
        "<urn:C> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:D> . <urn:s> a <urn:C> ."
    )
    assert isomorphic(
        Graph().parse(data=infer(source, "turtle", mode), format="nquads"),
        Graph().parse(data=source, format="turtle"),
    )


@pytest.mark.parametrize(
    ("arguments", "error"),
    [
        (("", "turtle", "rdfs", "invalid IRI"), ValueError),
        (("", "unknown", "rdfs"), NotImplementedError),
        (("", "turtle", "unknown"), NotImplementedError),
        (("<urn:s> <urn:p>", "turtle", "rdfs"), ValueError),
    ],
)
def test_invalid_requests_fail_before_any_inference(arguments, error):
    with pytest.raises(error):
        infer(*arguments)
