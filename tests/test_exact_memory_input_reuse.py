"""An unchanged exact Memory graph reuses its native copy (ADR 0091).

The copy is reused only when the graph's context set holds the very same row
objects as when it was copied: the same count and every row identical. Every
other case copies again, so each outcome must equal a fresh copy's.
"""

import gc
import threading

import pyshacl_turbo as turbo
import pytest
import rdflib
import rdflib_turbo
from rdflib import BNode, Graph, Literal, URIRef
from rdflib.namespace import RDF, XSD
from rdflib_turbo._native import shacl as native

SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<urn:S> sh:targetClass <urn:C> ;
    sh:property [ sh:path <urn:p> ; sh:datatype xsd:integer ; sh:maxCount 1 ] ;
    sh:property [ sh:path <urn:q> ; sh:node <urn:N> ] ;
    sh:property [ sh:path <urn:label> ; sh:languageIn ( "en" ) ] .
<urn:N> sh:property [ sh:path <urn:r> ; sh:minLength 2 ] .
"""

C = URIRef("urn:C")
P = URIRef("urn:p")
Q = URIRef("urn:q")
R = URIRef("urn:r")
LABEL = URIRef("urn:label")
COPIES = native._INPUT_COPIES


def data(graph):
    for index in range(4):
        focus = URIRef(f"urn:f{index}")
        nested = BNode()
        graph.add((focus, RDF.type, C))
        graph.add((focus, P, Literal(index)))
        graph.add((focus, Q, nested))
        graph.add((nested, R, Literal("x" if index == 2 else "xy")))
        graph.add((focus, LABEL, Literal(f"label {index}", lang="en")))
    return graph


SHAPES_GRAPH = Graph().parse(data=SHAPES, format="turtle")


def outcome(result):
    conforms, report, text = result
    return conforms, rdflib.compare.to_isomorphic(report), text


class Subclass(Graph):
    pass


def reference(graph, **options):
    """The outcome of a fresh copy that can never be reused."""
    copy = Subclass()
    for triple in graph:
        copy.add(triple)
    return outcome(turbo.validate(copy, shacl_graph=SHAPES_GRAPH, **options))


def validate(graph, **options):
    return outcome(turbo.validate(graph, shacl_graph=SHAPES_GRAPH, **options))


class Counted:
    """Native copies built and reused by the calls inside the block."""

    def __enter__(self):
        self.start = (COPIES.built, COPIES.reused)
        return self

    def __exit__(self, *_):
        self.built = COPIES.built - self.start[0]
        self.reused = COPIES.reused - self.start[1]


@pytest.fixture(autouse=True)
def empty_registry():
    COPIES.clear()
    yield
    COPIES.clear()


def key(graph):
    return graph.store._Memory__ctx_to_str(graph)


def rows(graph):
    return graph.store._Memory__contextTriples[key(graph)]


def first_label(graph):
    return next(iter(graph.triples((URIRef("urn:f0"), LABEL, None))))


def nested(graph, index):
    return next(graph.objects(URIRef(f"urn:f{index}"), Q))


# Each mutation is one way RDFLib (or a program reaching into it) changes the
# rows of an exact Memory graph. Every one must be observed.
MUTATIONS = {
    "add": lambda g: g.add((URIRef("urn:f0"), P, Literal(9))),
    "remove": lambda g: g.remove((nested(g, 2), R, Literal("x"))),
    "remove-pattern": lambda g: g.remove((nested(g, 2), None, None)),
    "remove-everything": lambda g: g.remove((None, None, None)),
    "set": lambda g: g.set((nested(g, 2), R, Literal("xy"))),
    "iadd": lambda g: g.__iadd__([(URIRef("urn:f1"), P, Literal(7))]),
    "isub": lambda g: g.__isub__([(URIRef("urn:f1"), P, Literal(1))]),
    "addN": lambda g: g.addN([(URIRef("urn:f1"), P, Literal("no", datatype=XSD.integer), g)]),
    "parse": lambda g: g.parse(data='<urn:f2> <urn:p> "no" .', format="turtle"),
    "update-insert": lambda g: g.update('INSERT DATA { <urn:f3> <urn:p> "no" }'),
    "update-delete": lambda g: g.update('DELETE WHERE { ?n <urn:r> "x" }'),
    "store-add": lambda g: g.store.add((URIRef("urn:f0"), P, Literal(8)), context=g),
    "store-remove": lambda g: g.store.remove((None, LABEL, None), context=g),
    "direct-discard": lambda g: rows(g).discard(first_label(g)),
    "direct-add": lambda g: rows(g).add((URIRef("urn:f0"), P, Literal(5))),
    "direct-swap": lambda g: (
        rows(g).discard(first_label(g)),
        rows(g).add((URIRef("urn:f0"), LABEL, Literal("label 0", lang="de"))),
    ),
    "readd-equal": lambda g: (
        g.remove(first_label(g)),
        g.add((URIRef("urn:f0"), LABEL, Literal("label 0", lang="en"))),
    ),
    "language-case": lambda g: (
        g.remove(first_label(g)),
        g.add((URIRef("urn:f0"), LABEL, Literal("label 0", lang="EN"))),
    ),
    "language-other": lambda g: (
        g.remove(first_label(g)),
        g.add((URIRef("urn:f0"), LABEL, Literal("label 0", lang="fr"))),
    ),
}


@pytest.mark.parametrize("mutation", sorted(MUTATIONS))
def test_every_mutation_is_observed(mutation):
    graph = data(Graph())
    validate(graph)
    with Counted() as unchanged:
        assert validate(graph) == reference(graph)
    assert (unchanged.built, unchanged.reused) == (0, 1)
    MUTATIONS[mutation](graph)
    with Counted() as changed:
        after = validate(graph)
    assert changed.reused == 0, "a changed graph never reuses its copy"
    assert after == reference(graph)
    with Counted() as again:
        assert validate(graph) == after
    # An empty context keeps no copy: building it costs nothing.
    assert (again.built, again.reused) == ((0, 1) if len(graph) else (1, 0))


def test_equal_but_not_identical_rows_rebuild():
    graph = data(Graph())
    validate(graph)
    original = first_label(graph)
    graph.remove(original)
    replacement = (
        URIRef(str(original[0])),
        URIRef(str(original[1])),
        Literal("label 0", lang="EN"),
    )
    assert replacement == original
    graph.add(replacement)
    with Counted() as counted:
        after = validate(graph)
    assert (counted.built, counted.reused) == (1, 0)
    assert after == reference(graph)


def test_duplicate_add_keeps_the_same_rows():
    graph = data(Graph())
    validate(graph)
    graph.add(first_label(graph))
    with Counted() as counted:
        assert validate(graph) == reference(graph)
    assert counted.reused == 1


def test_graphs_sharing_a_store_keep_their_own_contexts():
    dataset = rdflib.Dataset()
    first = Graph(store=dataset.store, identifier=URIRef("urn:one"))
    second = Graph(store=dataset.store, identifier=URIRef("urn:two"))
    data(first)
    data(second).remove((nested(second, 2), R, Literal("x")))
    assert validate(first) != validate(second)
    assert len(COPIES) == 2
    dataset.graph(URIRef("urn:two")).add((URIRef("urn:f1"), P, Literal(4)))
    with Counted() as counted:
        assert validate(first) == reference(first)
        assert validate(second) == reference(second)
    assert (counted.built, counted.reused) == (1, 1)


def test_graphs_with_one_identifier_on_one_store_see_each_others_changes():
    store = rdflib.plugins.stores.memory.Memory()
    first = data(Graph(store=store, identifier=URIRef("urn:same")))
    second = Graph(store=store, identifier=URIRef("urn:same"))
    assert validate(first) == validate(second)
    assert len(COPIES) == 1
    second.remove((nested(second, 2), R, Literal("x")))
    with Counted() as counted:
        assert validate(first) == reference(first)
    assert counted.reused == 0
    assert validate(first)[0]


def test_replacing_the_store_never_reuses():
    graph = data(Graph())
    validate(graph)
    other = data(Graph())
    other.remove((nested(other, 2), R, Literal("x")))
    graph._Graph__store = other.store
    graph._Graph__identifier = other.identifier
    with Counted() as counted:
        assert validate(graph) == reference(graph)
    assert counted.reused == 0


@pytest.mark.parametrize("source", ["subclass", "simple-memory", "dataset", "conjunctive"])
def test_other_sources_never_keep_a_copy(source):
    if source == "subclass":
        graph = data(Subclass())
    elif source == "simple-memory":
        graph = data(Graph(store="SimpleMemory"))
    elif source == "dataset":
        graph = data(rdflib.Dataset())
    else:
        with pytest.warns(DeprecationWarning):
            graph = data(rdflib.ConjunctiveGraph())
    with Counted() as counted:
        first = validate(graph)
        assert validate(graph) == first
    assert counted.reused == 0
    assert len(COPIES) == 0


def test_a_foreign_term_drops_the_kept_copy():
    class Foreign(URIRef):
        pass

    graph = data(Graph())
    validate(graph)
    assert len(COPIES) == 1
    graph.add((Foreign("urn:f9"), RDF.type, C))
    with Counted() as counted:
        assert validate(graph) == reference(graph)
        validate(graph)
    assert counted.reused == 0
    assert len(COPIES) == 0


@pytest.mark.parametrize(
    "options",
    [
        {"abort_on_first": True},
        {"inference": "rdfs"},
        {"inference": "rdfs", "inplace": True},
        {"conformance": "current"},
    ],
    ids=["abort", "inference", "inplace", "profile"],
)
def test_call_options_keep_fresh_copy_outcomes(options):
    graph = data(Graph())
    validate(graph)
    for _ in range(2):
        expected = reference(graph, **options)
        assert validate(graph, **options) == expected


def test_inplace_inference_changes_are_observed():
    graph = data(Graph())
    graph.add((URIRef("urn:D"), rdflib.RDFS.subClassOf, C))
    graph.add((URIRef("urn:f9"), RDF.type, URIRef("urn:D")))
    graph.add((URIRef("urn:f9"), P, Literal("no", datatype=XSD.integer)))
    before = validate(graph)
    turbo.validate(graph, shacl_graph=SHAPES_GRAPH, inference="rdfs", inplace=True)
    assert (URIRef("urn:f9"), RDF.type, C) in graph
    with Counted() as counted:
        after = validate(graph)
    assert counted.reused == 0
    assert after == reference(graph)
    assert after != before


def test_the_copy_is_released_with_its_store():
    graph = data(Graph())
    validate(graph)
    assert len(COPIES) == 1
    del graph
    gc.collect()
    assert len(COPIES) == 0


def test_a_store_cycle_is_collectable():
    graph = data(Graph())
    graph.store.owner = graph
    validate(graph)
    del graph
    gc.collect()
    assert len(COPIES) == 0


def test_a_reused_identity_never_hits_a_released_copy():
    seen = {}
    for round in range(8):
        graph = data(Graph())
        if round % 2:
            graph.remove((nested(graph, 2), R, Literal("x")))
        seen.setdefault(id(graph.store), []).append(round)
        assert validate(graph) == reference(graph)
        del graph
        gc.collect()


def test_at_most_four_copies_are_kept_least_recently_used_first():
    graphs = [data(Graph()) for _ in range(5)]
    for graph in graphs[:4]:
        validate(graph)
    validate(graphs[0])
    validate(graphs[4])
    assert len(COPIES) == 4
    with Counted() as kept:
        for graph in (graphs[0], graphs[2], graphs[3], graphs[4]):
            validate(graph)
    assert (kept.built, kept.reused) == (0, 4)
    with Counted() as evicted:
        validate(graphs[1])
    assert (evicted.built, evicted.reused) == (1, 0)


def test_release_drops_one_copy():
    graph, other = data(Graph()), data(Graph())
    validate(graph)
    validate(other)
    assert rdflib_turbo.release_input_copy(graph) is True
    assert rdflib_turbo.release_input_copy(graph) is False
    assert rdflib_turbo.release_input_copy(Subclass()) is False
    assert len(COPIES) == 1
    with Counted() as counted:
        validate(graph)
        validate(other)
    assert (counted.built, counted.reused) == (1, 1)


def test_concurrent_validation_sees_one_consistent_state():
    graph = data(Graph())
    violation = (nested(graph, 2), R, Literal("x"))
    states = {}
    for present in (True, False):
        if not present:
            graph.remove(violation)
        states[present] = reference(graph)
    graph.add(violation)
    assert states[True] != states[False]
    failures = []
    stop = threading.Event()

    def mutate():
        present = True
        while not stop.is_set():
            (graph.remove if present else graph.add)(violation)
            present = not present

    def check():
        try:
            for _ in range(25):
                result = validate(graph)
                if result not in (states[True], states[False]):
                    failures.append(result)
        except Exception as error:  # pragma: no cover - reported below
            failures.append(error)

    mutator = threading.Thread(target=mutate)
    checkers = [threading.Thread(target=check) for _ in range(4)]
    mutator.start()
    for thread in checkers:
        thread.start()
    for thread in checkers:
        thread.join()
    stop.set()
    mutator.join()
    assert failures == []
    assert validate(graph) == reference(graph)


def test_concurrent_reuse_of_an_unchanged_graph():
    graph = data(Graph())
    expected = reference(graph)
    results = []

    def check():
        for _ in range(25):
            results.append(validate(graph))

    threads = [threading.Thread(target=check) for _ in range(4)]
    with Counted() as counted:
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
    assert all(result == expected for result in results)
    assert counted.built + counted.reused == 100
    assert counted.reused >= 96
