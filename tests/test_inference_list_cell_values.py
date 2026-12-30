"""A list cell can have several values, for example after an owl:sameAs statement.

OWL 2 RL matches every value: LIST needs `T(?z, rdf:first, ?a)` for each cell, and any
binding of `?a` counts. So a rule must not depend on the value that comes first in the
graph, nor on the step in which a value arrived.
"""

import itertools
import threading

import pytest
from rdflib import OWL, RDF, RDFS, URIRef
from rdflib_turbo import Dataset, Store

from .inference_observers import union_graph

PREFIX = """
@prefix : <urn:t:> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
ERROR = URIRef("http://www.daml.org/2002/03/agents/agent-ont#error")


def term(name):
    return URIRef(f"urn:t:{name}")


def messages(graph):
    return {str(value) for value in graph.objects(None, ERROR)}


def reports(text):
    return lambda graph: any(text in message for message in messages(graph))


def holds(*statement):
    return lambda graph: tuple(statement) in graph


# Rule -> (axiom with the list :l, facts that need :two in the cell :k, conclusion).
# The first cell has :one, and :k has the values :other and :two.
RULES = {
    "intersectionOf": (
        ":E owl:intersectionOf :l .",
        ":x a :one, :two .",
        holds(term("x"), RDF.type, term("E")),
    ),
    "hasKey": (
        ":C owl:hasKey :l .",
        ":x a :C ; :one 1 ; :two 1 . :y a :C ; :one 1 ; :two 1 .",
        holds(term("x"), OWL.sameAs, term("y")),
    ),
    "propertyChainAxiom": (
        ":chain owl:propertyChainAxiom :l .",
        ":x :one :y . :y :two :z .",
        holds(term("x"), term("chain"), term("z")),
    ),
    "AllDisjointClasses": (
        ":d a owl:AllDisjointClasses ; owl:members :l .",
        ":x a :one, :two .",
        reports("have a common individual urn:t:x"),
    ),
    "AllDisjointProperties": (
        ":d a owl:AllDisjointProperties ; owl:members :l .",
        ":x :one :y ; :two :y .",
        reports("not really disjoint"),
    ),
    "AllDifferent": (
        ":d a owl:AllDifferent ; owl:members :l .",
        ":one owl:sameAs :two .",
        reports("'sameAs' and 'AllDifferent'"),
    ),
    "distinctMembers": (
        ":d a owl:AllDifferent ; owl:distinctMembers :l .",
        ":one owl:sameAs :two .",
        reports("'sameAs' and 'AllDifferent'"),
    ),
}
CELLS = [
    ":l rdf:first :one ; rdf:rest :k .",
    ":k rdf:rest rdf:nil .",
    ":k rdf:first :other .",
    ":k rdf:first :two .",
]
PAIRS = [rule for rule in RULES if rule.startswith(("All", "distinct"))]


def closure(*steps, route="dataset"):
    if route == "store":
        with Store() as store:
            for step in steps:
                store.parse(data=PREFIX + step).infer(inference="owlrl")
            return union_graph(store)
    graph = Dataset()
    for step in steps:
        graph.parse(data=PREFIX + step)
        (graph.infer_delta if route == "delta" else graph.infer)(inference="owlrl")
    return union_graph(graph)


@pytest.mark.parametrize("rule", RULES)
def test_every_value_of_a_cell_counts_in_any_order(rule):
    axiom, facts, follows = RULES[rule]
    for cells in itertools.permutations(CELLS):
        assert follows(closure(" ".join([axiom, facts, *cells]))), cells


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("rule", RULES)
def test_every_value_of_a_cell_counts_in_any_step(rule, route):
    axiom, facts, follows = RULES[rule]
    first, last, other, two = CELLS
    for steps in (
        (other, " ".join([axiom, facts, first, last, two])),
        (two, " ".join([axiom, facts, first, last, other])),
        (" ".join([axiom, facts, first, last, other]), two),
        (" ".join([facts, other, two]), " ".join([axiom, first, last])),
        (" ".join([axiom, first, last, other, two]), facts),
    ):
        assert follows(closure(*steps, route=route)), steps


@pytest.mark.parametrize("rule", RULES)
def test_a_value_in_the_first_cell_counts_too(rule):
    axiom, facts, follows = RULES[rule]
    head = [":l rdf:first :other .", ":l rdf:first :one .", ":l rdf:rest :k ."]
    for cells in itertools.permutations([*head, ":k rdf:first :two ; rdf:rest rdf:nil ."]):
        assert follows(closure(" ".join([axiom, facts, *cells]))), cells


@pytest.mark.parametrize("rule", RULES)
def test_every_rest_of_a_cell_counts_in_any_order(rule):
    axiom, facts, follows = RULES[rule]
    cells = [
        ":l rdf:first :one .",
        ":l rdf:rest :j .",
        ":l rdf:rest :k .",
        ":j rdf:first :other ; rdf:rest rdf:nil .",
        ":k rdf:first :two ; rdf:rest rdf:nil .",
    ]
    for order in itertools.permutations(cells):
        assert follows(closure(" ".join([axiom, facts, *order]))), order


@pytest.mark.parametrize("before", [":two", ":other"])
@pytest.mark.parametrize("prop", ["members", "distinctMembers"])
def test_a_contradiction_through_sameas_is_reported_when_the_list_comes_later(prop, before):
    """The cell gets its second value by eq-rep-o in the first step."""
    first = ":other owl:sameAs :two . :k rdf:first :other ."
    later = f":d a owl:AllDifferent ; owl:{prop} :l . :l rdf:first {before} ; rdf:rest :k . "
    later += ":k rdf:rest rdf:nil ."
    follows = RULES["AllDifferent"][2]
    for steps in ((first, later), (later, first), (first + later,), (later + first,)):
        assert follows(closure(*steps)), steps


@pytest.mark.parametrize("rule", ["propertyChainAxiom", *PAIRS])
@pytest.mark.parametrize("cell", [":one, :two", ":two, :one"])
def test_two_values_of_one_cell_are_no_two_members(rule, cell):
    """They are alternatives, so no rule may take both from the same cell."""
    axiom, facts, follows = RULES[rule]
    for cells in (
        f":l rdf:first {cell} ; rdf:rest rdf:nil .",
        f":l rdf:first {cell} ; rdf:rest :k . :k rdf:first :other ; rdf:rest rdf:nil .",
    ):
        graph = closure(f"{axiom} {facts} {cells}")
        assert not follows(graph)
        assert not messages(graph)


@pytest.mark.parametrize("rule", PAIRS)
def test_two_branches_of_a_list_are_no_pair(rule):
    axiom, facts, follows = RULES[rule]
    cells = (
        ":l rdf:first :a ; rdf:rest :j, :k . :j rdf:first :one ; rdf:rest rdf:nil . "
        ":k rdf:first :two ; rdf:rest rdf:nil ."
    )
    assert not follows(closure(f"{axiom} {facts} {cells}"))


@pytest.mark.parametrize("rule", ["intersectionOf", "hasKey", "propertyChainAxiom"])
def test_a_value_of_a_cell_that_reaches_no_end_does_not_count(rule):
    axiom, facts, follows = RULES[rule]
    cells = (
        ":l rdf:first :one ; rdf:rest :j, :k . :j rdf:first :other ; rdf:rest rdf:nil . "
        ":k rdf:first :two ."
    )
    assert not follows(closure(f"{axiom} {facts} {cells}"))


@pytest.mark.parametrize("rule", PAIRS)
def test_an_ordinary_contradiction_gives_one_message(rule):
    """Also when owl:sameAs puts both names in both cells, as in owlrl."""
    axiom, facts, _ = RULES[rule]
    cells = ":l rdf:first :one ; rdf:rest :k . :k rdf:first :two ; rdf:rest rdf:nil ."
    assert len(messages(closure(f"{axiom} {facts} {cells}"))) == 1
    assert len(messages(closure(f"{axiom} {cells}", facts))) == 1


# Rule -> (axiom, a contradiction of :one with :two in :x, one of :other with :two in :y).
UNRELATED = {
    "AllDisjointClasses": (
        RULES["AllDisjointClasses"][0],
        ":x a :one, :two .",
        ":y a :other, :two .",
    ),
    "AllDisjointProperties": (
        RULES["AllDisjointProperties"][0],
        ":x :one :v ; :two :v .",
        ":x :other :w ; :two :w .",
    ),
}


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("values", [":one, :other", ":other, :one"])
@pytest.mark.parametrize("rule", UNRELATED)
def test_every_individual_gets_a_message_for_unrelated_values(rule, values, route):
    axiom, first, second = UNRELATED[rule]
    lists = [
        f":l rdf:first {values} ; rdf:rest :k . :k rdf:first :two ; rdf:rest rdf:nil .",
        f":l rdf:first :two ; rdf:rest :k . :k rdf:first {values} ; rdf:rest rdf:nil .",
    ]
    for cells in lists:
        for steps in (
            (f"{axiom} {cells} {first} {second}",),
            (f"{axiom} {cells} {first}", second),
            (f"{axiom} {cells} {second}", first),
        ):
            assert len(messages(closure(*steps, route=route))) == 2, steps


@pytest.mark.parametrize("values", [":one, :other", ":other, :one"])
def test_a_second_contradiction_of_a_later_round_is_reported(values):
    """:y gets its class :other only through a subclass."""
    axiom = RULES["AllDisjointClasses"][0]
    cells = f":l rdf:first {values} ; rdf:rest :k . :k rdf:first :two ; rdf:rest rdf:nil ."
    facts = ":x a :one, :two . :y a :two ; :p 1 . :p rdfs:domain :C . :C rdfs:subClassOf :other ."
    found = messages(closure(f"{axiom} {cells} {facts}"))
    assert len(found) == 2
    assert {message.rsplit(" ", 1)[1] for message in found} == {"urn:t:x", "urn:t:y"}


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
@pytest.mark.parametrize("rule", UNRELATED)
def test_an_individual_gets_one_message_for_several_values(rule, route):
    """The message is the same for each order of the statements."""
    axiom, first, second = UNRELATED[rule]
    second = second.replace(":y", ":x").replace(":w", ":v")
    found = set()
    for values in (":one, :other", ":other, :one"):
        cells = f":l rdf:first {values} ; rdf:rest :k . :k rdf:first :two ; rdf:rest rdf:nil ."
        for facts in (f"{first} {second}", f"{second} {first}"):
            for text in (f"{axiom} {cells} {facts}", f"{facts} {cells} {axiom}"):
                result = messages(closure(text, route=route))
                assert len(result) == 1, text
                found |= set(result)
    assert len(found) == 1


@pytest.mark.parametrize("values", ["", " , :q"])
def test_a_long_chain_does_not_use_up_the_stack(values):
    size = 5000
    cells = " ".join(
        f":c{i} rdf:first {f':p {values}' if i else ':start'} ; rdf:rest "
        + ("rdf:nil ." if i == size - 1 else f":c{i + 1} .")
        for i in range(size)
    )
    # Only one node starts the chain, so the work grows with its length and not faster.
    facts = ":n0 :start :n1 . " + " ".join(f":n{i} :p :n{i + 1} ." for i in range(1, size + 1))
    graph = Dataset().parse(data=f"{PREFIX} :chain owl:propertyChainAxiom :c0 . {cells} {facts}")
    size_before = threading.stack_size(1 << 20)
    try:
        # A crash would end the whole test run, so there is nothing to catch here.
        thread = threading.Thread(target=graph.infer, kwargs={"inference": "owlrl"})
        thread.start()
        thread.join()
    finally:
        threading.stack_size(size_before)
    ends = {str(end) for end in union_graph(graph).objects(term("n0"), term("chain"))}
    assert ends == {f"urn:t:n{size}"}


@pytest.mark.parametrize("rule", ["intersectionOf", "hasKey", "propertyChainAxiom"])
def test_many_double_cells_do_not_multiply(rule):
    """Forty cells with two values make 2**40 lists."""
    size = 40
    cells = " ".join(
        f":c{i} rdf:first :p{i}, :q{i} ; rdf:rest "
        + ("rdf:nil ." if i == size - 1 else f":c{i + 1} .")
        for i in range(size)
    )
    if rule == "intersectionOf":
        facts = ":x a " + ", ".join(f":q{i}" for i in range(size - 1)) + " ."
        axiom = ":E owl:intersectionOf :c0 ."
        last = f" :x a :q{size - 1} ."
    elif rule == "hasKey":
        values = " ".join(f"; :p{i} {i} ; :q{i} {i}" for i in range(size - 1))
        facts = f":x a :C {values} . :y a :C {values} ."
        axiom = ":C owl:hasKey :c0 ."
        last = f" :x :q{size - 1} 1 . :y :q{size - 1} 1 ."
    else:
        facts = " ".join(f":n{i} :p{i} :n{i + 1} ; :q{i} :n{i + 1} ." for i in range(size - 1))
        axiom = ":chain owl:propertyChainAxiom :c0 ."
        last = f" :n{size - 1} :q{size - 1} :end ."
    follows = {
        "intersectionOf": holds(term("x"), RDF.type, term("E")),
        "hasKey": holds(term("x"), OWL.sameAs, term("y")),
        "propertyChainAxiom": holds(term("n0"), term("chain"), term("end")),
    }[rule]
    assert not follows(closure(f"{axiom} {cells} {facts}"))
    assert follows(closure(f"{axiom} {cells} {facts} {last}"))


def test_members_of_two_paths_are_not_mixed():
    """:x has the first member of one path and the last member of the other one."""
    axiom = ":E owl:intersectionOf :l . :l rdf:first :a ; rdf:rest :j, :k ."
    cells = (
        ":j rdf:first :b ; rdf:rest :j2 . :j2 rdf:first :c ; rdf:rest rdf:nil . "
        ":k rdf:first :d ; rdf:rest :k2 . :k2 rdf:first :e ; rdf:rest rdf:nil ."
    )
    graph = closure(
        f"{axiom} {cells} :mixed a :a, :b, :e . :one a :a, :b, :c . :two a :a, :d, :e ."
    )
    instances = set(graph.subjects(RDF.type, term("E")))
    assert instances == {term("one"), term("two")}


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
def test_an_instance_gets_every_value_and_joins_through_one(route):
    """cls-int1 needs one value of a cell; cls-int2 and scm-int give each of them."""
    list_ = ":E owl:intersectionOf :l . :l rdf:first :A ; rdf:rest :k . :k rdf:rest rdf:nil ."
    values = ":k rdf:first :B, :C ."
    facts = ":given a :E . :x a :A, :C . :no a :A ."
    for steps in (
        (f"{list_} {values} {facts}",),
        (facts, f"{values} {list_}"),
        (f"{list_} :k rdf:first :B . {facts}", ":k rdf:first :C ."),
        (f"{list_} :k rdf:first :C . {facts}", ":k rdf:first :B ."),
    ):
        graph = closure(*steps, route=route)
        for name in ("given", "x"):
            types = set(graph.objects(term(name), RDF.type))
            assert {term(kind) for kind in "EABC"} <= types, (name, steps)
        assert (term("no"), RDF.type, term("E")) not in graph
        above = set(graph.objects(term("E"), RDFS.subClassOf))
        assert {term(kind) for kind in "ABC"} <= above


@pytest.mark.parametrize("route", ["dataset", "delta", "store"])
def test_a_type_of_a_later_round_can_match_the_second_value(route):
    """:x gets :C through :D, and then what the class :E and its members give."""
    source = (
        ":E owl:intersectionOf :l ; rdfs:subClassOf :Top . "
        ":l rdf:first :A ; rdf:rest :k . :k rdf:first :B, :C ; rdf:rest rdf:nil . "
        ":x a :A ; :p :y . :p rdfs:domain :D . :D rdfs:subClassOf :C ."
    )
    axiom, last = source.rsplit(" :D ", 1)
    for steps in ((source,), (axiom, f":D {last}")):
        types = set(closure(*steps, route=route).objects(term("x"), RDF.type))
        assert {term(kind) for kind in ("A", "B", "C", "D", "E", "Top")} <= types


def test_a_cell_can_have_an_ordinary_type():
    """rdf:List as a type of the cells changes nothing."""
    axiom, facts, follows = RULES["propertyChainAxiom"]
    graph = closure(f"{axiom} {facts} {' '.join(CELLS)} :l a rdf:List . :k a rdf:List .")
    assert follows(graph)
    assert (term("l"), RDF.type, RDF.List) in graph
