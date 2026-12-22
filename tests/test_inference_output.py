"""Ordinary output drops only generalized and repeated statements (ADR 0089)."""

import pytest
from rdflib import Literal, Namespace, URIRef
from rdflib.namespace import OWL, RDF, RDFS, XSD
from rdflib_turbo import Dataset, Graph, InferenceOutput, Store

EX = Namespace("urn:inference-output:")
ADDED = URIRef("urn:inference-output:added")
# ex:a ex:s "value" is derivable only through a statement with a literal subject.
ASSERTED = {
    (EX.a, EX.p, Literal("value")),
    (EX.p, OWL.inverseOf, EX.q),
    (EX.q, RDFS.subPropertyOf, EX.r),
    (EX.r, OWL.inverseOf, EX.s),
    (EX.a, RDF.type, EX.C),
    (EX.C, RDFS.subClassOf, EX.D),
    (EX.a, RDFS.label, Literal("A")),
    (EX.b, EX.n, Literal("1", datatype=XSD.integer)),
    (EX.c, EX.n, Literal("1.0", datatype=XSD.decimal)),
    (EX.C, RDF.type, RDFS.Class),
}
FLAGS = [
    {},
    {"axiomatic_triples": True, "datatype_axioms": True},
]


def run(api, mode, output, flags, destination=ADDED):
    """Every (triple, graph) an API's call added to a store holding ASSERTED."""
    dataset = Dataset()
    for triple in ASSERTED:
        dataset.default_graph.add(triple)
    before = set(dataset.quads())
    options = {"inference": mode, "destination": destination, **flags}
    if output is not None:
        options["output"] = output
    if api == "dataset":
        dataset.infer(**options)
    elif api == "graph":
        dataset.default_graph.infer(**options)
    elif api == "store":
        dataset.store.backend.infer(**options)
    elif api == "transaction":
        with dataset.store.backend.transaction() as transaction:
            transaction.infer(**options)
    else:
        delta = dataset.infer_delta(**options)
        assert set(delta.quads()) == set(dataset.quads()) - before
    after = set(dataset.quads())
    assert before <= after
    return after - before


@pytest.mark.parametrize("flags", FLAGS, ids=["plain", "axioms"])
@pytest.mark.parametrize("mode", ["rdfs", "owlrl", "both"])
@pytest.mark.parametrize("api", ["dataset", "graph", "store", "transaction", "delta"])
def test_ordinary_output_is_the_new_rdf_part_of_the_generalized_output(api, mode, flags):
    ordinary = run(api, mode, InferenceOutput.ORDINARY, flags)
    generalized = run(api, mode, InferenceOutput.GENERALIZED, flags)
    assert ordinary == {
        quad
        for quad in generalized
        if not isinstance(quad[0], Literal) and quad[:3] not in ASSERTED
    }
    assert any(isinstance(quad[0], Literal) for quad in generalized)
    assert (EX.a, RDF.type, EX.D, ADDED) in ordinary or mode == "owlrl"


@pytest.mark.parametrize("mode", ["rdfs", "owlrl", "both"])
@pytest.mark.parametrize("api", ["dataset", "graph", "store", "transaction", "delta"])
def test_default_output_is_ordinary(api, mode):
    default = run(api, mode, None, {})
    assert default == run(api, mode, InferenceOutput.ORDINARY, {})
    assert not any(isinstance(quad[0], Literal) for quad in default)
    assert not {quad[:3] for quad in default} & ASSERTED


@pytest.mark.parametrize("destination", [None, ADDED])
def test_ordinary_conclusions_through_literal_subjects_are_kept(destination):
    added = {q[:3] for q in run("dataset", "owlrl", "ordinary", {}, destination)}
    assert (EX.a, EX.s, Literal("value")) in added
    assert not any(isinstance(subject, Literal) for subject, _, _ in added)


def test_generalized_rdfs_output_repeats_asserted_literal_statements():
    label = (EX.a, RDFS.label, Literal("A"), ADDED)
    assert label in run("dataset", "rdfs", InferenceOutput.GENERALIZED, {})
    assert label not in run("dataset", "rdfs", InferenceOutput.ORDINARY, {})


def test_ordinary_output_keeps_the_callers_generalized_statements_and_saturates():
    graph = Graph()
    mine = (Literal("mine"), EX.p, EX.a)
    for triple in (*ASSERTED, mine):
        graph.add(triple)
    graph.infer(output="ordinary")
    assert [t for t in graph if isinstance(t[0], Literal)] == [mine]
    size = len(graph)
    graph.infer(output="ordinary")
    assert len(graph) == size


def test_unknown_output_fails_before_any_write():
    dataset = Dataset()
    dataset.default_graph.add((EX.a, RDF.type, EX.C))
    with Store() as store:
        for owner in (dataset, dataset.default_graph, store):
            with pytest.raises(ValueError, match="everything"):
                owner.infer(output="everything")
    with pytest.raises(ValueError, match="everything"):
        dataset.infer_delta(output="everything")
    with pytest.raises(ValueError, match="everything"):
        store_native = dataset.store.backend._native
        store_native.infer("rdfs", output="everything")
    # A failed native operation aborts its transaction even when it is caught.
    with pytest.raises(RuntimeError, match="closed"):
        with dataset.store.backend.transaction() as transaction:
            transaction.update("INSERT DATA { <urn:s> <urn:p> <urn:o> }")
            with pytest.raises(ValueError, match="everything"):
                transaction._native.infer("rdfs", output="everything")
    assert len(dataset.default_graph) == 1
