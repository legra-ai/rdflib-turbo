"""Native owners capture policy before I/O and retain it across scoped handles."""

import pytest
from rdflib import Dataset as ReferenceDataset
from rdflib import Graph as ReferenceGraph
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Graph, Store, resolve_conformance
from rdflib_turbo._canonical import canonical_store
from rdflib_turbo._native import NativeDataset, NativeStore
from rdflib_turbo._reads import _INPUT_TERMS

CURRENT = " \tcurrent\n"
UNAVAILABLE = "rdf=1.1;rdfs=1.1"
ROW = (URIRef("urn:owner:s"), URIRef("urn:owner:p"), Literal("value"))


@pytest.mark.parametrize("constructor", [NativeDataset, NativeStore, Store, Graph, Dataset])
def test_owner_captures_readonly_native_policy(constructor):
    owner = constructor(conformance=CURRENT)
    assert owner.conformance.requested == CURRENT
    assert owner.conformance.policy_id == resolve_conformance().policy_id
    with pytest.raises(AttributeError):
        owner.conformance = resolve_conformance()


@pytest.mark.parametrize("constructor", [NativeDataset, NativeStore, Store, Graph, Dataset])
@pytest.mark.parametrize("profile", ["latest", UNAVAILABLE, None])
def test_owner_rejects_invalid_or_unavailable_policy(constructor, profile):
    expected = (
        TypeError if profile is None else ValueError if profile == "latest" else NotImplementedError
    )
    with pytest.raises(expected):
        constructor(conformance=profile)


@pytest.mark.parametrize("constructor", [NativeStore, Store])
def test_preflight_precedes_persistent_store_open(constructor, tmp_path):
    path = tmp_path / "must-not-open"
    with pytest.raises(NotImplementedError):
        constructor(str(path), conformance=UNAVAILABLE)
    assert not path.exists()


def test_views_copies_and_transactions_inherit_owner_policy():
    owner = Store(conformance=CURRENT)
    dataset = Dataset(store=owner)
    graph = dataset.graph(URIRef("urn:owner:graph"))
    graph.add(ROW)
    assert len(graph) == 1
    for view in (dataset, dataset.default_graph, graph, dataset.copy(), graph.copy()):
        assert view.conformance.requested == CURRENT
        assert view.conformance.policy_id == owner.conformance.policy_id
    with owner.transaction() as transaction:
        view = Graph(store=transaction, identifier=graph.identifier)
        assert len(view) == 1
        assert transaction.conformance.requested == CURRENT
        assert view.copy().conformance.requested == CURRENT
    assert transaction.conformance.requested == CURRENT
    native = NativeDataset(conformance=CURRENT)
    assert native.copy().conformance.requested == CURRENT


def test_persistent_handles_retain_policy_metadata_after_close(tmp_path):
    path = tmp_path / "policy-store"
    identifier = URIRef("urn:owner:persistent")
    with Store(path, conformance=CURRENT) as owner:
        Graph(store=owner, identifier=identifier).add(ROW)
    assert owner.conformance.requested == CURRENT
    with Store(path, conformance="current") as reopened:
        assert list(Graph(store=reopened, identifier=identifier)) == [ROW]
        assert reopened.conformance.requested == "current"


def test_independent_canonical_and_inferred_owners_retain_policy():
    dataset = Dataset(conformance=CURRENT)
    dataset.default_graph.add(ROW)
    canonical = canonical_store(dataset.default_graph, 1_000_000)
    assert canonical.conformance.requested == CURRENT
    delta = dataset.infer_delta(inference="rdfs")
    assert delta.conformance.requested == CURRENT
    native = NativeDataset(conformance=CURRENT)
    native.load('<urn:s> <urn:p> "value" .', "nt")
    native_delta, _ = native.infer_delta("rdfs")
    assert native_delta.conformance.requested == CURRENT


def test_explicit_view_selection_checks_owner_without_replacing_its_policy():
    owner = Store(conformance=CURRENT)
    assert Graph(store=owner, conformance="current").conformance.requested == CURRENT
    for constructor in (Graph, Dataset):
        with pytest.raises(NotImplementedError):
            constructor(store=owner, conformance=UNAVAILABLE)
    assert owner.conformance.requested == CURRENT
    assert len(owner) == 0


@pytest.mark.parametrize(
    ("profile", "expected"),
    [(UNAVAILABLE, NotImplementedError), ("latest", ValueError), (None, TypeError)],
)
def test_failed_transaction_view_selection_aborts_prior_writes(profile, expected):
    owner = Store(conformance=CURRENT)
    with pytest.raises(RuntimeError, match="closed"):
        with owner.transaction() as transaction:
            graph = Graph(store=transaction)
            graph.add(ROW)
            with pytest.raises(expected):
                Graph(store=transaction, conformance=profile)
            len(graph)
    assert len(owner) == 0


def test_explicit_import_captures_policy_and_refuses_before_consuming_input():
    class InputGraph(ReferenceGraph):
        def __iter__(self):
            raise AssertionError("input consumed before profile preflight")

    class InputDataset(ReferenceDataset):
        def quads(self, *args):
            raise AssertionError("quads called before profile preflight")

        def graphs(self, *args):
            raise AssertionError("graphs called before profile preflight")

    for graph in (InputGraph(), InputDataset()):
        with pytest.raises(NotImplementedError):
            Dataset.from_rdflib(graph, conformance=UNAVAILABLE)
    source = ReferenceGraph().add(ROW)
    imported = Dataset.from_rdflib(source, conformance=CURRENT)
    assert list(imported.default_graph) == [ROW]
    assert imported.conformance.requested == CURRENT


def test_native_import_refuses_before_requesting_an_iterator():
    class Input:
        def __iter__(self):
            raise AssertionError("iterator requested before preflight")

    with pytest.raises(NotImplementedError):
        NativeStore.from_records(Input(), Input(), _INPUT_TERMS, conformance=UNAVAILABLE)
