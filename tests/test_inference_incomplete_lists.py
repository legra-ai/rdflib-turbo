"""A list in an OWL axiom can be missing, empty, incomplete or a loop.

A graph that holds only part of an ontology must not get conclusions that the whole
ontology doesn't give. So the rules that need every member of a list wait until the
list is complete: cells with rdf:first and rdf:rest, and rdf:nil after the last one.
"""

import pytest
from owlrl import DeductiveClosure
from rdflib import OWL, RDF, BNode, Graph, Literal, URIRef
from rdflib.compare import isomorphic
from rdflib_turbo import Dataset, Store, _native

from .corrected_owlrl import OWLRL_Semantics, RDFS_OWLRL_Semantics, RDFS_Semantics
from .inference_observers import physical_keys, union_graph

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
        ":C owl:hasKey :l . :x a :C ; :p 1 ; :q 1 . :y a :C ; :p 1 ; :q 2 . :z a :C ; :p 3 . "
        ":same a :C ; :p 1 ; :q 2 .",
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
COMPLETE = ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO ; rdf:rest rdf:nil ."
INCOMPLETE = {
    "missing": "",
    "empty": "rdf:nil",
    "rest without first": ":l rdf:rest rdf:nil .",
    "no rest": ":l rdf:first ONE .",
    "rest without a cell": ":l rdf:first ONE ; rdf:rest :m .",
    "every member but no nil": ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO .",
    "no first in the first cell": ":l rdf:rest :m . :m rdf:first TWO ; rdf:rest rdf:nil .",
    "no first in the last cell": ":l rdf:first ONE ; rdf:rest :m . :m rdf:rest rdf:nil .",
}
# These two already end in rdf:nil, so more cells would make a second list.
CAN_GROW = [shape for shape in INCOMPLETE if shape not in {"empty", "rest without first"}]
LOOPS = {
    "loop": ":l rdf:first ONE ; rdf:rest :m . :m rdf:first TWO ; rdf:rest :l .",
    "loop without members": ":l rdf:rest :l .",
}
ALL_MEMBERS = {
    "intersectionOf": (":ab", RDF.type, ":E"),
    "hasKey": (":y", OWL.sameAs, ":same"),
    "propertyChainAxiom": (":x", ":r", ":z"),
}
ROUTES = ["dataset", "delta", "store", "transaction", "persistent"]
MODES = ["rdfs", "owlrl", "both"]
E_TYPE = URIRef("urn:t:E")


def term(value):
    return URIRef(value.replace(":", "urn:t:", 1)) if value.startswith(":") else value


def document(rule, shape):
    axiom = RULES[rule][0]
    if shape == "rdf:nil":
        axiom, shape = axiom.replace(":l", "rdf:nil"), ""
    return PREFIX + axiom + members(rule, shape)


def members(rule, shape):
    _, one, two = RULES[rule]
    return shape.replace("ONE", one).replace("TWO", two)


def conclusion(rule):
    return tuple(map(term, ALL_MEMBERS[rule]))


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
@pytest.mark.parametrize("shape", ["complete", *INCOMPLETE])
@pytest.mark.parametrize("rule", RULES)
def test_every_list_rule_matches_the_corrected_reference(rule, shape, mode, tmp_path):
    source = document(rule, {"complete": COMPLETE, **INCOMPLETE}[shape])
    actual = infer("dataset", mode, tmp_path, source)
    assert isomorphic(actual, reference(mode, source))
    if rule in ALL_MEMBERS:
        assert (conclusion(rule) in actual) == (shape == "complete" and mode != "rdfs")


def conclusions(graph):
    """Everything but the list itself, with diagnostics by their message."""
    return {
        (None if isinstance(s, BNode) else s, p, o)
        for s, p, o in graph
        if p not in {RDF.first, RDF.rest} and term(":m") not in {s, o} and term(":l") not in {s, o}
    }


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("rule", RULES)
def test_a_part_of_a_list_gives_nothing_that_the_whole_list_does_not_give(rule, mode, tmp_path):
    whole = conclusions(infer("dataset", mode, tmp_path, document(rule, COMPLETE)))
    for shape, cells in INCOMPLETE.items():
        if cells == "rdf:nil":
            continue
        part = conclusions(infer("dataset", mode, tmp_path, document(rule, cells)))
        assert part <= whole, shape


@pytest.mark.parametrize("route", ROUTES)
@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("shape", INCOMPLETE)
@pytest.mark.parametrize("rule", ALL_MEMBERS)
def test_rules_that_need_all_members_wait_for_the_whole_list(rule, shape, mode, route, tmp_path):
    source = document(rule, INCOMPLETE[shape])
    actual = infer(route, mode, tmp_path, source)
    assert conclusion(rule) not in actual
    if rule == "intersectionOf":
        assert set(actual.subjects(RDF.type, E_TYPE)) == {term(":e")}
    elif rule == "hasKey":
        assert not any(s != o and p == OWL.sameAs for s, p, o in actual)
    else:
        assert not set(actual.triples((None, term(":r"), None)))


@pytest.mark.parametrize("route", ROUTES)
@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("shape", CAN_GROW)
@pytest.mark.parametrize("rule", ALL_MEMBERS)
def test_the_conclusion_comes_when_the_list_is_completed(rule, shape, mode, route, tmp_path):
    steps = (document(rule, INCOMPLETE[shape]), PREFIX + members(rule, COMPLETE))
    actual = infer(route, mode, tmp_path, *steps)
    assert conclusion(rule) in actual
    assert isomorphic(actual, reference(mode, *steps))


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("rule", ALL_MEMBERS)
def test_inference_can_complete_a_list(rule, mode, tmp_path):
    cells = COMPLETE.replace(
        ":m rdf:first TWO", ":start rdfs:subPropertyOf rdf:first . :m :start TWO"
    )
    source = document(rule, cells)
    actual = infer("dataset", mode, tmp_path, source)
    assert conclusion(rule) in actual
    assert isomorphic(actual, reference(mode, source))


@pytest.mark.parametrize("mode", ["owlrl", "both"])
def test_a_list_that_is_cut_gives_nothing_to_later_things(mode):
    graph = Dataset().parse(data=document("intersectionOf", COMPLETE))
    graph.infer(inference=mode)
    graph.remove((term(":m"), RDF.rest, None, None))
    graph.parse(data=PREFIX + ":later a :A, :B .").infer(inference=mode)
    assert set(union_graph(graph).subjects(RDF.type, E_TYPE)) == {term(":e"), term(":ab")}


@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("shape", INCOMPLETE)
@pytest.mark.parametrize("rule", ALL_MEMBERS)
def test_shacl_inference_waits_for_the_whole_list(rule, shape, mode):
    source = document(rule, INCOMPLETE[shape])
    actual = Graph().parse(data=_native.shacl.infer(source, "turtle", mode), format="nquads")
    assert conclusion(rule) not in actual


# Several rdf:first or rdf:rest make several lists. Each row has the conclusions that
# at least one of them gives; these must all come, and no other one.
SEVERAL = {
    "two firsts": (
        ":l rdf:first ONE, TWO ; rdf:rest rdf:nil .",
        {
            "intersectionOf": {":a", ":b", ":ab", ":e"},
            "hasKey": {":x :y", ":x :same", ":y :same", ":v :x"},
            "propertyChainAxiom": {":x :y", ":y :z", ":v :w"},
        },
    ),
    "two rests": (
        ":l rdf:first ONE ; rdf:rest rdf:nil, :m . :m rdf:first TWO ; rdf:rest rdf:nil .",
        {
            "intersectionOf": {":a", ":ab", ":e"},
            "hasKey": {":x :y", ":x :same", ":y :same"},
            "propertyChainAxiom": {":x :y", ":x :z"},
        },
    ),
    "two rests, one cut off": (
        ":l rdf:first ONE ; rdf:rest rdf:nil, :m . :m rdf:first TWO .",
        {
            "intersectionOf": {":a", ":ab", ":e"},
            "hasKey": {":x :y", ":x :same", ":y :same"},
            "propertyChainAxiom": {":x :y"},
        },
    ),
    "two rests, both cut off": (
        ":l rdf:first ONE ; rdf:rest :n, :m . :m rdf:first TWO .",
        {"intersectionOf": {":e"}, "hasKey": set(), "propertyChainAxiom": set()},
    ),
}


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("shape", SEVERAL)
@pytest.mark.parametrize("rule", ALL_MEMBERS)
def test_a_cell_with_several_values_gives_what_each_list_gives(rule, shape, mode, tmp_path):
    cells, allowed = SEVERAL[shape]
    source = document(rule, cells)
    if rule == "hasKey":
        source += " :v a :C ; :p 4 ; :q 1 ."
    actual = infer("dataset", mode, tmp_path, source)
    if rule == "intersectionOf":
        found = {f":{item[6:]}" for item in actual.subjects(RDF.type, E_TYPE)}
    else:
        predicate = OWL.sameAs if rule == "hasKey" else term(":r")
        pairs = {(s, o) for s, o in actual.subject_objects(predicate) if s != o}
        found = {f":{s[6:]} :{o[6:]}" for s, o in pairs}
    pairs = allowed[rule]
    assert pairs <= found
    if rule == "hasKey":
        # owl:sameAs is symmetric and transitive, and here everything is in one group.
        names = {name for pair in pairs for name in pair.split()}
        pairs = {f"{one} {two}" for one in names for two in names if one != two}
    assert found <= pairs


@pytest.mark.parametrize("mode", ["owlrl", "both"])
@pytest.mark.parametrize("shape", LOOPS)
@pytest.mark.parametrize("rule", RULES)
def test_a_loop_is_an_error_that_names_the_list(rule, shape, mode, tmp_path):
    source = document(rule, LOOPS[shape])
    with pytest.raises(ValueError, match="recursive rdf:rest"):
        reference(mode, source)
    with pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>"):
        infer("dataset", mode, tmp_path, source)


@pytest.mark.parametrize("route", ROUTES)
@pytest.mark.parametrize("rule", ["intersectionOf", "unionOf", "oneOf", "propertyChainAxiom"])
def test_a_loop_that_arrives_later_leaves_nothing_of_the_failed_step(rule, route, tmp_path):
    first = document(rule, COMPLETE.replace("rdf:nil", ":n"))
    second = PREFIX + ":n rdf:first :new ; rdf:rest :l . :later a :A, :B ; :p :y ."
    failed = pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>")
    if route in {"dataset", "delta"}:
        graph = Dataset().parse(data=first).infer(inference="owlrl").parse(data=second)
        before = physical_keys(graph)
        with failed:
            (graph.infer_delta if route == "delta" else graph.infer)(inference="owlrl")
        assert physical_keys(graph) == before
        return
    path = tmp_path / "store" if route == "persistent" else None
    with Store(path) as store:
        store.parse(data=first).infer(inference="owlrl")
        before = physical_keys(store)
        if route == "transaction":
            with failed, store.transaction() as transaction:
                transaction.parse(data=second).infer(inference="owlrl")
        else:
            store.parse(data=second)
            before = physical_keys(store)
            with failed:
                store.infer(inference="owlrl")
        assert physical_keys(store) == before


@pytest.mark.parametrize("rule", ["intersectionOf", "unionOf", "oneOf", "propertyChainAxiom"])
def test_a_loop_that_inference_makes_is_an_error(rule, tmp_path):
    cells = (
        COMPLETE.replace("rdf:rest rdf:nil", ":next :l") + " :next rdfs:subPropertyOf rdf:rest ."
    )
    with pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>"):
        infer("dataset", "owlrl", tmp_path, document(rule, cells))


# Several rdf:rest values, of which one leads into a loop, in every order.
ONE_LOOP = {
    "beside rdf:nil": [":l rdf:first ONE", ":l rdf:rest rdf:nil", ":l rdf:rest :l"],
    "beside a cell": [
        ":l rdf:first ONE",
        ":l rdf:rest :m",
        ":l rdf:rest :n",
        ":m rdf:first TWO ; rdf:rest rdf:nil",
        ":n rdf:first TWO ; rdf:rest :l",
    ],
    "behind a cell": [
        ":l rdf:first ONE",
        ":l rdf:rest :m",
        ":m rdf:first TWO",
        ":m rdf:rest rdf:nil",
        ":m rdf:rest :m",
    ],
}


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("shape", ONE_LOOP)
@pytest.mark.parametrize("rule", RULES)
def test_a_loop_beside_a_complete_list_is_an_error_in_any_order(rule, shape, route, tmp_path):
    statements = ONE_LOOP[shape]
    for order in (statements, statements[::-1], statements[1:] + statements[:1]):
        source = document(rule, " . ".join(order) + " .")
        with pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>"):
            infer(route, "owlrl", tmp_path, source)


@pytest.mark.parametrize("same", [":n owl:sameAs :l .", ":l owl:sameAs :n ."])
@pytest.mark.parametrize("before", [True, False])
@pytest.mark.parametrize("rule", RULES)
def test_a_loop_that_sameas_closes_is_an_error_in_any_order(rule, before, same, tmp_path):
    cells = COMPLETE.replace("rdf:nil", ":n") + " :n rdf:first ONE ; rdf:rest rdf:nil ."
    source = document(rule, f"{same} {cells}" if before else f"{cells} {same}")
    with pytest.raises(ValueError, match="recursive rdf:rest reference"):
        infer("dataset", "owlrl", tmp_path, source)


@pytest.mark.parametrize("rule", RULES)
def test_two_lists_that_sameas_joins_are_no_loop(rule, tmp_path):
    source = document(rule, COMPLETE) + (
        " :k owl:sameAs :l ; rdf:first :a ; rdf:rest :k2 . :k2 rdf:first :b ; rdf:rest rdf:nil ."
    )
    infer("dataset", "owlrl", tmp_path, source)


CLASS_AXIOMS = ["intersectionOf", "unionOf", "oneOf"]


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("rule", CLASS_AXIOMS)
def test_an_inferred_link_to_a_loop_that_was_there_is_an_error(rule, route, tmp_path):
    cells = COMPLETE.replace("rdf:rest rdf:nil", ":next :k") + (
        " :next rdfs:subPropertyOf rdf:rest . :k rdf:first :A ; rdf:rest :k2 . "
        ":k2 rdf:first :A ; rdf:rest :k ."
    )
    with pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>"):
        infer(route, "owlrl", tmp_path, document(rule, cells))


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("rule", CLASS_AXIOMS)
def test_an_inferred_axiom_with_a_loop_is_an_error(rule, route, tmp_path):
    loop = members(rule, LOOPS["loop"])
    source = f"{PREFIX} {loop} :E :has :l . :has rdfs:subPropertyOf owl:{rule} ."
    with pytest.raises(ValueError, match="recursive rdf:rest reference: <urn:t:l>"):
        infer(route, "owlrl", tmp_path, source)


@pytest.mark.parametrize("rule", CLASS_AXIOMS)
def test_an_inferred_loop_that_no_axiom_uses_stops_nothing(rule, tmp_path):
    source = document(rule, COMPLETE) + (
        " :next rdfs:subPropertyOf rdf:rest . :k rdf:first 1 ; :next :k2 . "
        ":k2 rdf:first 2 ; :next :k . :k3 rdf:first 3 ; :next :k2 ."
    )
    actual = infer("dataset", "owlrl", tmp_path, source)
    assert isomorphic(actual, reference("owlrl", source))


@pytest.mark.parametrize("rule", CLASS_AXIOMS)
def test_inferred_links_to_one_shared_tail_are_no_loop(rule, tmp_path):
    source = document(rule, COMPLETE) + (
        " :next rdfs:subPropertyOf rdf:rest . :k rdf:first 1 ; :next :m . "
        ":k2 rdf:first 2 ; :next :m . :k3 rdf:first 3 ; :next :k2 ."
    )
    actual = infer("dataset", "owlrl", tmp_path, source)
    assert isomorphic(actual, reference("owlrl", source))


@pytest.mark.parametrize("mode", MODES)
def test_a_loop_in_a_list_that_no_rule_reads_stops_nothing(mode, tmp_path):
    source = document("intersectionOf", COMPLETE) + " :a :list :k . :k rdf:first 1 ; rdf:rest :k ."
    actual = infer("dataset", mode, tmp_path, source)
    assert (term(":ab") in set(actual.subjects(RDF.type, E_TYPE))) == (mode != "rdfs")
    assert isomorphic(actual, reference(mode, source))


@pytest.mark.parametrize("rule", RULES)
def test_rdfs_closures_read_no_list(rule, tmp_path):
    source = document(rule, LOOPS["loop"])
    assert isomorphic(infer("dataset", "rdfs", tmp_path, source), reference("rdfs", source))
