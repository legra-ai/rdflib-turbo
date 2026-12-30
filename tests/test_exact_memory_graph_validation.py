"""An exact RDFLib Graph on its own Memory store validates from one native copy.

Class-targeted Core programs over an ordinary Graph used to read every focus
node's values back through ``Graph.objects`` during validation. For an exact
``rdflib.Graph`` on the default ``Memory`` store holding only exact RDFLib
terms no user code can observe those reads, so the native copy taken at the
start of the call is the authority. Subclasses, Boolean words and
``abort_on_first`` keep the live source path.
"""

import pyshacl_turbo as turbo
import pytest
import rdflib
from rdflib import BNode, Graph, Literal, URIRef
from rdflib.namespace import RDF, XSD

SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<urn:S> sh:targetClass <urn:C> ;
    sh:property [ sh:path <urn:p> ; sh:datatype xsd:integer ; sh:minCount 1 ] ;
    sh:property [ sh:path <urn:q> ; sh:node <urn:N> ] .
<urn:N> sh:property [ sh:path <urn:r> ; sh:minLength 2 ] .
"""

C = URIRef("urn:C")
LIVE = ("objects", "subjects", "transitive_subjects", "subject_objects")


def data(graph):
    for index in range(4):
        focus = URIRef(f"urn:f{index}")
        nested = BNode()
        graph.add((focus, RDF.type, C))
        graph.add((focus, URIRef("urn:p"), Literal(index)))
        graph.add((focus, URIRef("urn:q"), nested))
        graph.add((nested, URIRef("urn:r"), Literal("x" if index == 2 else "xy")))
        graph.add((focus, URIRef("urn:label"), Literal(f"label {index}", lang="en")))
    graph.add((URIRef("urn:f3"), URIRef("urn:p"), Literal("no", datatype=XSD.integer)))
    return graph


@pytest.fixture
def live_reads(monkeypatch):
    calls = []
    for name in LIVE:
        original = getattr(Graph, name)

        def counted(self, *args, _original=original, _name=name, **kwargs):
            calls.append(_name)
            return _original(self, *args, **kwargs)

        monkeypatch.setattr(Graph, name, counted)
    return calls


def shapes():
    return Graph().parse(data=SHAPES, format="turtle")


def outcome(result):
    conforms, report, text = result
    return conforms, rdflib.compare.to_isomorphic(report), text


class Subclass(Graph):
    pass


def test_exact_memory_graph_reads_no_live_values(live_reads):
    exact = turbo.validate(data(Graph()), shacl_graph=shapes())
    assert live_reads == []
    reference = turbo.validate(data(Subclass()), shacl_graph=shapes())
    assert live_reads, "a Graph subclass keeps the live source path"
    assert not exact[0]
    assert outcome(exact) == outcome(reference)


def test_exact_memory_graph_observes_mutation_between_calls(live_reads):
    graph = data(Graph())
    first = turbo.validate(graph, shacl_graph=shapes())
    graph.remove((URIRef("urn:f3"), URIRef("urn:p"), Literal("no", datatype=XSD.integer)))
    for nested in graph.objects(URIRef("urn:f2"), URIRef("urn:q")):
        graph.set((nested, URIRef("urn:r"), Literal("xy")))
    live_reads.clear()
    second = turbo.validate(graph, shacl_graph=shapes())
    assert live_reads == []
    assert not first[0]
    assert second[0]


def test_exact_graph_reads_only_its_own_memory_context(live_reads):
    dataset = rdflib.Dataset()
    data(dataset.graph(URIRef("urn:other")))
    graph = Graph(store=dataset.store, identifier=URIRef("urn:mine"))
    graph.add((URIRef("urn:f0"), RDF.type, C))
    graph.add((URIRef("urn:f0"), URIRef("urn:p"), Literal(1)))
    conforms, report, _ = turbo.validate(graph, shacl_graph=shapes())
    assert live_reads == []
    assert conforms, report.serialize(format="turtle")


@pytest.mark.parametrize(
    "variant",
    ["boolean", "abort", "subject-subclass", "predicate-subclass", "object-subclass"],
)
def test_live_authority_remains_where_it_is_observable(live_reads, variant):
    graph = data(Graph())
    options = {}
    if variant == "boolean":
        graph.add((URIRef("urn:f0"), URIRef("urn:flag"), Literal(True)))
    elif variant == "abort":
        options["abort_on_first"] = True
    else:

        class Foreign(URIRef):
            pass

        row = [URIRef("urn:f9"), RDF.type, C]
        row[["subject", "predicate", "object"].index(variant.split("-")[0])] = Foreign(
            str(row[["subject", "predicate", "object"].index(variant.split("-")[0])])
        )
        graph.add(tuple(row))
    actual = turbo.validate(graph, shacl_graph=shapes(), **options)
    assert live_reads
    copy = Subclass()
    for triple in graph:
        copy.add(triple)
    assert outcome(actual) == outcome(turbo.validate(copy, shacl_graph=shapes(), **options))


@pytest.mark.parametrize(
    ("row", "message"),
    [
        ((URIRef("urn:s"), BNode(), Literal(1)), "RDF predicates must be IRIs"),
        ((URIRef("urn:s"), URIRef("urn:p"), URIRef("urn:not an iri")), "Invalid"),
    ],
)
def test_exact_memory_graph_rejects_rows_like_any_ordinary_graph(row, message):
    failures = []
    for container in (Graph, Subclass):
        graph = data(container())
        graph.add(row)
        with pytest.raises(ValueError) as failure:
            turbo.validate(graph, shacl_graph=shapes())
        failures.append(str(failure.value))
    assert failures[0] == failures[1]
    assert message.lower() in failures[0].lower()


def test_exact_memory_graph_treats_a_literal_subject_like_any_ordinary_graph():
    outcomes = []
    for container in (Graph, Subclass):
        graph = data(container())
        graph.add((Literal("s"), URIRef("urn:p"), Literal(1)))
        # As pySHACL, a newer pyshacl-turbo validates it.
        try:
            outcomes.append(outcome(turbo.validate(graph, shacl_graph=shapes())))
        except ValueError as error:
            assert "subjects must be iris or blank nodes" in str(error).lower()
            outcomes.append(str(error))
    assert outcomes[0] == outcomes[1]
