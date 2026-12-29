"""A list in an OWL axiom can be missing, empty, incomplete or a loop.

A graph that holds only part of an ontology must not get conclusions from the
absence of the rest. Every closure here is compared with owlrl's.
"""

import pytest
from owlrl import DeductiveClosure
from rdflib import OWL, RDF, Graph, Literal, URIRef
from rdflib.compare import isomorphic
from rdflib_turbo import Dataset, Store, _native

from .corrected_owlrl import OWLRL_Semantics, RDFS_OWLRL_Semantics, RDFS_Semantics
from .inference_observers import union_graph

SEMANTICS = {"rdfs": RDFS_Semantics, "owlrl": OWLRL_Semantics, "both": RDFS_OWLRL_Semantics}

PREFIX = """
@prefix : <urn:t:> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
# Rule -> (its axiom with the list :l, facts, first member, second member).
RULES = {
    "intersectionOf": (
        ":E owl:intersectionOf :l . :x a :D . :a a :A . :b a :B . :ab a :A, :B . :e a :E .",
        ":A",
        ":B",
    ),
    "unionOf": (":E owl:unionOf :l . :x a :D . :a a :A . :b a :B .", ":A", ":B"),
    "oneOf": (":E owl:oneOf :l . :x a :D .", ":a", ":b"),
    "hasKey": (
        ":C owl:hasKey :l . :x a :C ; :p 1 ; :q 1 . :y a :C ; :p 1 ; :q 2 . :z a :C ; :p 3 .",
        ":p",
        ":q",
    ),
    "propertyChainAxiom": (
        ":r owl:propertyChainAxiom :l . :x :p :y . :y :q :z . :v :q :w .",
        ":p",
        ":q",
    ),
    "AllDifferent": (
        ":d a owl:AllDifferent ; owl:members :l . :a owl:sameAs :b . :x a :D .",
        ":a",
        ":b",
    ),
    "distinctMembers": (
        ":d a owl:AllDifferent ; owl:distinctMembers :l . :a owl:sameAs :b . :x a :D .",
        ":a",
        ":b",
    ),
    "AllDisjointProperties": (
        ":d a owl:AllDisjointProperties ; owl:members :l . :x :p :y ; :q :y .",
        ":p",
        ":q",
    ),
    "AllDisjointClasses": (
        ":d a owl:AllDisjointClasses ; owl:members :l . :x a :A, :B .",
        ":A",
        ":B",
    ),
}
WITHOUT_MEMBERS = {
    "missing": "",
    "empty": "rdf:nil",
    "rest without first": ":l rdf:rest rdf:nil .",
}
FINITE = {
    **WITHOUT_MEMBERS,
    "complete": ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO ; rdf:rest rdf:nil .",
    "no rest": ":l rdf:first ONE .",
    "rest without a cell": ":l rdf:first ONE ; rdf:rest :m .",
    "no nil": ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO .",
    "no first in the first cell": ":l rdf:rest :m . :m rdf:first TWO ; rdf:rest rdf:nil .",
    "no first in the last cell": ":l rdf:first ONE ; rdf:rest :m . :m rdf:rest rdf:nil .",
}
LOOPS = {
    "loop": ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO ; rdf:rest :l .",
    "loop without members": ":l rdf:rest :l .",
}
ROUTES = ["dataset", "delta", "store", "transaction", "persistent"]
MODES = ["rdfs", "owlrl", "both"]
E_TYPE = URIRef("urn:t:E")


def document(rule, shape):
    axiom, one, two = RULES[rule]
    if shape == "rdf:nil":
        axiom, shape = axiom.replace(":l", "rdf:nil"), ""
    return PREFIX + axiom + shape.replace("ONE", one).replace("TWO", two)


def ordinary(graph):
    result = Graph()
    for subject, predicate, value in graph:
        if not isinstance(subject, Literal) and isinstance(predicate, URIRef):
            result.add((subject, predicate, value))
    return result


def reference(mode, *documents):
    graph = Graph()
    for source in documents:
        graph.parse(data=source, format="turtle")
        DeductiveClosure(SEMANTICS[mode]).expand(graph)
    return ordinary(graph)


def infer(route, mode, path, *documents):
    """The closure after every document, inferred again after each of them."""
    if route in {"dataset", "delta"}:
        graph = Dataset()
        for source in documents:
            graph.parse(data=source)
            (graph.infer_delta if route == "delta" else graph.infer)(inference=mode)
        return union_graph(graph)
    with Store(path / "store" if route == "persistent" else None) as store:
        for source in documents:
            if route == "transaction":
                with store.transaction() as transaction:
                    transaction.parse(data=source).infer(inference=mode)
            else:
                store.parse(data=source).infer(inference=mode)
        return union_graph(store)


@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("shape", FINITE)
@pytest.mark.parametrize("rule", RULES)
def test_every_list_rule_matches_owlrl_for_an_incomplete_list(rule, shape, mode, tmp_path):
    source = document(rule, FINITE[shape])
    actual = infer("dataset", mode, tmp_path, source)
    if rule == "hasKey":
        # owlrl leaves out the last key (ADR 0095), so its closure is no answer here.
        same = (URIRef("urn:t:x"), OWL.sameAs)
        expected = {"no rest", "rest without a cell", "no first in the last cell"}
        assert ((*same, URIRef("urn:t:y")) in actual) == (mode != "rdfs" and shape in expected)
        assert (*same, URIRef("urn:t:z")) not in actual
        return
    assert isomorphic(actual, reference(mode, source))


@pytest.mark.parametrize("route", ROUTES)
@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("shape", WITHOUT_MEMBERS)
def test_an_intersection_without_members_has_no_new_instances(shape, mode, route, tmp_path):
    actual = infer(route, mode, tmp_path, document("intersectionOf", WITHOUT_MEMBERS[shape]))
    assert set(actual.subjects(RDF.type, E_TYPE)) == {URIRef("urn:t:e")}


@pytest.mark.parametrize("route", ROUTES)
@pytest.mark.parametrize("mode", ["owlrl", "both"])
def test_a_list_that_arrives_later_gives_only_its_own_instances(mode, route, tmp_path):
    steps = (
        document("intersectionOf", FINITE["missing"]),
        PREFIX + ":l rdf:first :A ; rdf:rest :m . :m rdf:first :B ; rdf:rest rdf:nil .",
    )
    actual = infer(route, mode, tmp_path, *steps)
    assert set(actual.subjects(RDF.type, E_TYPE)) == {URIRef("urn:t:e"), URIRef("urn:t:ab")}
    assert isomorphic(actual, reference(mode, *steps))


@pytest.mark.parametrize("mode", ["owlrl", "both"])
def test_a_list_that_inference_completes_gives_only_its_own_instances(mode, tmp_path):
    source = document("intersectionOf", ":l :start :A . :start rdfs:subPropertyOf rdf:first .")
    actual = infer("dataset", mode, tmp_path, source)
    assert set(actual.subjects(RDF.type, E_TYPE)) == {
        URIRef("urn:t:e"),
        URIRef("urn:t:a"),
        URIRef("urn:t:ab"),
    }
    assert isomorphic(actual, reference(mode, source))


@pytest.mark.parametrize("mode", ["owlrl", "both"])
def test_a_removed_list_gives_nothing_to_later_things(mode):
    graph = Dataset().parse(data=document("intersectionOf", ":l rdf:first :A ; rdf:rest rdf:nil ."))
    graph.infer(inference=mode)
    graph.remove((URIRef("urn:t:l"), None, None, None))
    graph.parse(data=PREFIX + ":later a :A .").infer(inference=mode)
    assert set(union_graph(graph).subjects(RDF.type, E_TYPE)) == {
        URIRef("urn:t:e"),
        URIRef("urn:t:a"),
        URIRef("urn:t:ab"),
    }


@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("shape", WITHOUT_MEMBERS)
def test_shacl_inference_adds_no_instances_without_members(shape, mode):
    source = document("intersectionOf", WITHOUT_MEMBERS[shape])
    actual = Graph().parse(data=_native.shacl.infer(source, "turtle", mode), format="nquads")
    assert set(actual.subjects(RDF.type, E_TYPE)) == {URIRef("urn:t:e")}


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("shape", LOOPS)
@pytest.mark.parametrize("rule", RULES)
def test_a_loop_ends_with_an_error_or_with_the_members_found(rule, shape, mode, tmp_path):
    source = document(rule, LOOPS[shape])
    with pytest.raises(ValueError, match="recursive rdf:rest"):
        reference(mode, source)
    if rule in {"intersectionOf", "unionOf", "oneOf"}:
        actual = infer("dataset", mode, tmp_path, source)
        found = set(actual.subjects(RDF.type, E_TYPE))
        assert URIRef("urn:t:x") not in found
        if shape == "loop":
            assert found
    else:
        with pytest.raises(ValueError, match="recursive rdf:rest"):
            infer("dataset", mode, tmp_path, source)
