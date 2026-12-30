"""The order of a kept copy's rows never changes a result (ADR 0091).

A copy takes its rows subject by subject, in the order the store first saw the
subjects. Graph subclasses are copied through the checked path, in the order
they iterate, so they are the reference for every outcome.
"""

import os
import subprocess
import sys

import pyshacl_turbo as turbo
import pytest
import rdflib
import rdflib_turbo
from rdflib import BNode, Graph, Literal, URIRef
from rdflib.namespace import RDF
from rdflib_turbo._native import shacl as native

COPIES = native._INPUT_COPIES
SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<urn:S> sh:targetClass <urn:C> ;
    sh:property [ sh:path <urn:p> ; sh:datatype xsd:integer ; sh:maxCount 1 ] ;
    sh:property [ sh:path <urn:q> ; sh:node <urn:N> ] ;
    sh:property [ sh:path [ sh:inversePath <urn:next> ] ; sh:minCount 1 ] .
<urn:N> sh:property [ sh:path <urn:r> ; sh:minLength 2 ] .
"""
SHAPES_GRAPH = Graph().parse(data=SHAPES, format="turtle")
C, P, Q, R, NEXT = (URIRef(f"urn:{name}") for name in ("C", "p", "q", "r", "next"))


class Subclass(Graph):
    pass


@pytest.fixture(autouse=True)
def empty_registry():
    COPIES.clear()
    yield
    COPIES.clear()


def rows(count=40):
    """Rows whose subjects return after others were added, with violations."""
    nested = [BNode() for _ in range(count)]
    for index in range(count):
        yield URIRef(f"urn:f{index}"), RDF.type, C
        yield URIRef(f"urn:f{index}"), Q, nested[index]
    for index in reversed(range(count)):
        yield nested[index], R, Literal("x" if index % 7 == 0 else "xy")
        yield URIRef(f"urn:f{index}"), P, Literal("no" if index % 5 == 0 else index)
        yield URIRef(f"urn:f{index}"), NEXT, URIRef(f"urn:f{index + 1}")


def outcome(graph, shapes=SHAPES_GRAPH, **options):
    conforms, report, text = turbo.validate(graph, shacl_graph=shapes, **options)
    return conforms, rdflib.compare.to_isomorphic(report), text


def reference(graph, **options):
    copy = Subclass()
    for row in graph:
        copy.add(row)
    return outcome(copy, **options)


def filled(graph, triples):
    for row in triples:
        graph.add(row)
    return graph


def fresh_terms(triples):
    """Equal rows that share no term object, as line-based parsers produce."""
    for row in triples:
        yield tuple(
            Literal(str(term), datatype=term.datatype)
            if isinstance(term, Literal)
            else type(term)(str(term))
            for term in row
        )


@pytest.mark.parametrize("terms", [list, lambda triples: list(fresh_terms(triples))])
def test_first_and_repeated_reports_equal_an_unordered_copy(terms):
    graph = filled(Graph(), terms(rows()))
    expected = reference(graph)
    assert expected[0] is False
    built, reused = COPIES.built, COPIES.reused
    assert outcome(graph) == expected
    assert outcome(graph) == expected
    assert (COPIES.built - built, COPIES.reused - reused) == (1, 1)


def test_a_changed_and_a_released_graph_are_copied_in_full():
    graph = filled(Graph(), rows())
    outcome(graph)
    # The first subject loses every row and comes back last in the store.
    graph.remove((URIRef("urn:f0"), None, None))
    assert outcome(graph) == reference(graph)
    graph.add((URIRef("urn:f0"), RDF.type, C))
    graph.add((URIRef("urn:f0"), P, Literal("still not a number")))
    changed = outcome(graph)
    assert changed == reference(graph)
    assert rdflib_turbo.release_input_copy(graph) is True
    assert outcome(graph) == changed


def test_contexts_of_one_store_keep_their_own_rows():
    """The subject index covers every context; a copy holds only its own rows."""
    first = Graph(identifier="urn:g1")
    second = Graph(store=first.store, identifier="urn:g2")
    filled(first, list(rows())[::2])
    filled(second, list(rows())[::3])
    for graph in (first, second, first):
        assert outcome(graph) == reference(graph)


@pytest.mark.parametrize("kind", ["dataset", "conjunctive"])
def test_named_graphs_validate_as_before(kind):
    if kind == "dataset":
        graph = rdflib.Dataset(default_union=True)
    else:
        with pytest.warns(DeprecationWarning):
            graph = rdflib.ConjunctiveGraph()
    everything = list(rows())
    filled(graph.get_context(URIRef("urn:g1")), everything[::2])
    filled(graph.get_context(URIRef("urn:g2")), everything[1::2])
    merged = filled(Graph(), everything)
    assert outcome(graph)[:2] == outcome(merged)[:2]
    assert len(COPIES) == 1, "only the plain graph keeps a copy"


@pytest.mark.parametrize(
    "row",
    [
        (Literal("subject"), P, Literal(1)),
        (URIRef("urn:f1"), BNode(), Literal(1)),
        (URIRef("urn:f1"), Literal("predicate"), Literal(1)),
    ],
    ids=["literal-subject", "blank-predicate", "literal-predicate"],
)
def test_generalized_rows_have_the_same_outcome(row):
    def attempt(run):
        try:
            return run(graph)
        except Exception as error:
            return type(error), str(error)

    graph = filled(Graph(), [*rows(), row])
    expected = attempt(reference)
    # As pySHACL, a newer pyshacl-turbo validates data that has a literal as subject.
    if not isinstance(row[0], Literal):
        assert issubclass(expected[0], Exception)
    for _ in range(2):
        assert attempt(outcome) == expected
    assert len(COPIES) == 0


def test_a_foreign_subject_is_copied_through_the_checked_path():
    class Foreign(URIRef):
        def __hash__(self):
            return super().__hash__()

    graph = filled(Graph(), [(Foreign("urn:f999"), RDF.type, C), *rows()])
    assert outcome(graph) == reference(graph)
    assert len(COPIES) == 0


@pytest.mark.parametrize(
    "term",
    [
        rdflib_turbo.TripleTerm(URIRef("urn:a"), P, URIRef("urn:b")),
        rdflib_turbo.DirectionalLiteral("text", "ar", rdflib_turbo.BaseDirection.RTL),
    ],
    ids=["triple-term", "directional-literal"],
)
def test_rdf12_terms_are_copied_through_the_checked_path(term):
    def attempt(call):
        try:
            return call()
        except Exception as error:
            return type(error), str(error)

    graph = filled(Graph(), [*rows(), (URIRef("urn:f1"), URIRef("urn:says"), term)])
    expected = attempt(lambda: reference(graph))
    assert attempt(lambda: outcome(graph)) == expected
    assert attempt(lambda: outcome(graph)) == expected
    assert len(COPIES) == 0


PROGRAM = """
from rdflib import Graph, URIRef, Literal
from pyshacl_turbo import validate
graph = Graph()
ballast = [bytearray(1 << size % 17) for size in range({ballast})]
for index in range(300):
    graph.add((URIRef(f"urn:f{{index}}"), URIRef("urn:p"), Literal(index)))
    ballast.append(URIRef("urn:ballast" * (index % {ballast} + 1)))
shapes = Graph().parse(format="turtle", data='''
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:S> sh:targetNode <urn:f0> ; sh:sparql [ sh:select
  "SELECT $this ?value WHERE {{ ?value <urn:p> ?o . FILTER(BOUND($this)) }} LIMIT 5" ] .''')
print(validate(graph, shacl_graph=shapes)[2])
"""


def test_an_open_query_answer_does_not_follow_object_addresses():
    """LIMIT without ORDER BY shows the copy's row order: one hash seed, one answer."""
    answers = {
        subprocess.run(
            [sys.executable, "-c", PROGRAM.format(ballast=ballast)],
            env={**os.environ, "TURBO_ALIAS": "0", "PYTHONHASHSEED": "7"},
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        for ballast in (1, 50, 400)
    }
    assert len(answers) == 1
    assert "Value Node" in answers.pop()
