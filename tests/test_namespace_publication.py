"""Prepare namespace allocations and reserve publication before native commit."""

import sys
from threading import Barrier, Event, Thread
from time import sleep

import pytest
from rdflib import BNode, Literal, URIRef
from rdflib import Graph as ReferenceGraph
from rdflib_turbo import Graph, StoreDataset
from rdflib_turbo._namespaces import NamespaceBindings


def source(factory):
    owner = factory()
    owner.bind("before", URIRef("urn:before:"))
    view = owner if isinstance(owner, StoreDataset) else StoreDataset(store=owner.store)
    view.default_graph.add((URIRef("urn:kept"), URIRef("urn:p"), Literal("kept")))
    view.graph(BNode("kept-empty"))
    # Initialize facade metadata before injecting the allocation failure.
    tuple(owner.namespaces())
    return owner, view


def snapshot(owner, view):
    contexts = list(view.graphs())
    return (
        {(context.identifier, *triple) for context in contexts for triple in context},
        {context.identifier for context in contexts},
        dict(owner.namespaces()),
        owner.store._namespaces.revision,
    )


def fail_copy(mapping, failure, fail_at):
    calls = []

    class FailCopy(dict):
        def copy(self):
            calls.append(None)
            if len(calls) == fail_at:
                raise failure
            return FailCopy(self)

    return FailCopy(mapping), calls


def add_pending(pending):
    pending.bind("pending", URIRef("urn:pending:"))
    pending.add((URIRef("urn:added"), URIRef("urn:p"), Literal("new")))
    StoreDataset(store=pending.store).graph(URIRef("urn:created"))


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
@pytest.mark.parametrize("field", ("_namespaces", "_prefixes"))
def test_namespace_copy_failure_aborts_rdf_graph_domains_and_metadata(factory, field):
    owner, view = source(factory)
    before = snapshot(owner, view)
    identity = owner.store._namespaces
    failure = RuntimeError("injected namespace allocation failure")
    mapping, calls = fail_copy(getattr(identity, field), failure, fail_at=3)
    setattr(identity, field, mapping)

    with pytest.raises(RuntimeError) as caught:
        with owner.transaction() as pending:
            add_pending(pending)

    assert caught.value is failure
    assert len(calls) == 3
    assert owner.store._namespaces is identity
    assert snapshot(owner, view) == before
    owner.bind("after-failure", URIRef("urn:after-failure:"))


@pytest.mark.parametrize("field", ("_namespaces", "_prefixes"))
def test_delta_namespace_copy_failure_aborts_pending_inference(field):
    owner, view = source(StoreDataset)
    assert callable(getattr(owner, "infer_delta", None)), "Dataset requires atomic infer_delta"
    before = snapshot(owner, view)
    identity = owner.store._namespaces
    failure = RuntimeError("injected namespace allocation failure")
    mapping, calls = fail_copy(getattr(identity, field), failure, fail_at=2)
    setattr(identity, field, mapping)

    with pytest.raises(RuntimeError) as caught:
        owner.infer_delta(inference="rdfs")

    assert caught.value is failure
    assert len(calls) == 2
    assert snapshot(owner, view) == before
    owner.bind("after-failure", URIRef("urn:after-failure:"))


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
def test_namespace_publication_preserves_owner_and_escaped_transaction_independence(factory):
    owner, _ = source(factory)
    identity = owner.store._namespaces
    with owner.transaction() as pending:
        add_pending(pending)
    expected = dict(owner.namespaces())
    assert expected["pending"] == URIRef("urn:pending:")
    assert owner.store._namespaces is identity
    assert identity._namespaces is not pending.store._namespaces._namespaces
    assert identity._prefixes is not pending.store._namespaces._prefixes
    pending.bind("escaped", URIRef("urn:escaped:"))
    assert dict(owner.namespaces()) == expected


@pytest.mark.parametrize("operation", ("graph", "dataset", "delta"))
@pytest.mark.parametrize("commit_fails", (False, True))
def test_competing_namespace_bind_fails_fast_during_native_acceptance(operation, commit_fails):
    owner, view = source(Graph if operation == "graph" else StoreDataset)
    if operation == "delta":
        assert callable(getattr(owner, "infer_delta", None)), "Dataset requires atomic infer_delta"
    request, finished = Event(), Event()
    observed = []
    before = snapshot(owner, view)
    failure = RuntimeError("injected native commit failure")

    def competing_bind():
        assert request.wait(3), "Native acceptance did not reach its observed commit boundary"
        try:
            owner.bind("competing", URIRef("urn:competing:"))
        except BaseException as cause:
            observed.append(cause)
        else:
            observed.append(None)
        finally:
            finished.set()

    def at_accept():
        request.set()
        assert finished.wait(3), "Namespace mutation blocked instead of failing fast"

    class CommitGate:
        def __init__(self, native):
            self.native = native

        def __getattr__(self, name):
            return getattr(self.native, name)

        def commit(self):
            at_accept()
            if commit_fails:
                self.native.rollback()
                raise failure
            return self.native.commit()

        def accept(self):
            at_accept()
            if commit_fails:
                self.native.close()
                raise failure
            return self.native.accept()

    native_owner = owner.store.backend._native

    class OwnerGate:
        def __getattr__(self, name):
            return getattr(native_owner, name)

        def transaction(self):
            return CommitGate(native_owner.transaction())

        def _prepare_inference_changes(self, *args, **kwargs):
            return CommitGate(native_owner._prepare_inference_changes(*args, **kwargs))

    owner.store.backend._native = OwnerGate()

    thread = Thread(target=competing_bind)
    thread.start()
    try:
        try:
            if operation == "delta":
                owner.infer_delta(inference="rdfs")
            else:
                with owner.transaction() as pending:
                    add_pending(pending)
        except RuntimeError as caught:
            assert commit_fails and caught is failure
        else:
            assert not commit_fails
    finally:
        owner.store.backend._native = native_owner
        request.set()
        thread.join(3)
    assert not thread.is_alive()
    assert len(observed) == 1
    assert isinstance(observed[0], RuntimeError), observed
    assert "Namespace" in str(observed[0])
    assert "competing" not in dict(owner.namespaces())
    if commit_fails:
        assert snapshot(owner, view) == before
    owner.bind("after-commit", URIRef("urn:after-commit:"))


def test_prefix_coercion_cannot_resume_into_reserved_publication():
    namespaces = NamespaceBindings([("before", URIRef("urn:before:"))])
    entered, resume = Event(), Event()
    failures = []

    class Prefix:
        def __str__(self):
            entered.set()
            assert resume.wait(3)
            return "competing"

    def bind():
        try:
            namespaces.bind(Prefix(), "urn:competing:")
        except BaseException as cause:
            failures.append(cause)

    thread = Thread(target=bind)
    thread.start()
    assert entered.wait(3)
    replacement = namespaces.prepare_replacement(namespaces.copy())
    namespaces.reserve_replacement(replacement, namespaces.revision)
    try:
        resume.set()
        thread.join(3)
        assert not thread.is_alive()
        assert len(failures) == 1 and isinstance(failures[0], RuntimeError)
        namespaces.publish_replacement(replacement)
    except BaseException:
        namespaces.cancel_replacement(replacement)
        raise
    finally:
        resume.set()
        thread.join(3)
    assert namespaces.namespace("competing") is None


def test_two_map_snapshot_excludes_concurrent_mutation_and_publication():
    namespaces = NamespaceBindings([("before", URIRef("urn:before:"))])
    replacement = namespaces.prepare_replacement(namespaces.copy())
    revision = namespaces.revision
    entered, resume = Event(), Event()
    copied, order = [], []

    class PausingCopy(dict):
        def copy(self):
            entered.set()
            assert resume.wait(3)
            result = dict(self)
            order.append("copied")
            return result

    namespaces._namespaces = PausingCopy(namespaces._namespaces)

    def reserve():
        namespaces.reserve_replacement(replacement, revision)
        namespaces.cancel_replacement(replacement)

    changes = [
        lambda: namespaces.bind("during", "urn:during:"),
        lambda: namespaces.prepare_replacement(NamespaceBindings()),
        reserve,
    ]
    for change in changes[1:] + changes[:1]:
        entered.clear(), resume.clear(), order.clear()

        def run(change=change):
            change()
            order.append("changed")

        copier = Thread(target=lambda: copied.append(namespaces.copy()))
        changer = Thread(target=run)
        copier.start()
        assert entered.wait(3)
        changer.start()
        changer.join(0.05)
        assert order == []  # It waits for the copy, and does not fail.
        assert namespaces.namespace("before") == URIRef("urn:before:")
        resume.set()
        copier.join(3), changer.join(3)
        assert order == ["copied", "changed"]
    assert [dict(copy.items()) for copy in copied] == [{"before": URIRef("urn:before:")}] * 3
    assert namespaces.namespace("during") == URIRef("urn:during:")


def test_wrong_publication_token_cannot_release_another_reservation():
    namespaces = NamespaceBindings()
    staged = NamespaceBindings([("staged", URIRef("urn:staged:"))])
    prepared = namespaces.prepare_replacement(staged)
    other = namespaces.prepare_replacement(staged)
    namespaces.reserve_replacement(prepared, namespaces.revision)
    try:
        with pytest.raises(RuntimeError, match="does not own"):
            namespaces.publish_replacement(other)
        with pytest.raises(RuntimeError, match="does not own"):
            namespaces.cancel_replacement(other)
        with pytest.raises(RuntimeError, match="Namespace"):
            namespaces.bind("blocked", "urn:blocked:")
    finally:
        namespaces.cancel_replacement(prepared)
    assert namespaces.namespace("staged") is None
    namespaces.bind("released", "urn:released:")


def test_consumed_publication_and_stale_revision_fail_without_leaking_the_guard():
    namespaces = NamespaceBindings()
    staged = NamespaceBindings([("staged", URIRef("urn:staged:"))])
    prepared = namespaces.prepare_replacement(staged)
    namespaces.reserve_replacement(prepared, namespaces.revision)
    namespaces.publish_replacement(prepared)
    with pytest.raises(RuntimeError, match="changed"):
        namespaces.reserve_replacement(prepared, namespaces.revision)
    namespaces.bind("after-consumed", "urn:after-consumed:")
    prepared = namespaces.prepare_replacement(staged)
    revision = namespaces.revision
    namespaces.bind("intervening", "urn:intervening:")
    with pytest.raises(RuntimeError, match="changed"):
        namespaces.reserve_replacement(prepared, revision)
    assert namespaces.namespace("intervening") == URIRef("urn:intervening:")
    namespaces.bind("after-stale", "urn:after-stale:")


def in_threads(*jobs):
    """Run the jobs at the same time and give their errors."""
    start, errors = Barrier(len(jobs)), []

    def run(job):
        start.wait()
        try:
            job()
        except BaseException as cause:
            errors.append(f"{type(cause).__name__}: {cause}")

    threads = [Thread(target=run, args=(job,)) for job in jobs]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(30)
    assert not any(thread.is_alive() for thread in threads)
    return errors


@pytest.fixture
def quick_switches():
    interval = sys.getswitchinterval()
    sys.setswitchinterval(1e-6)
    yield
    sys.setswitchinterval(interval)


FACTORIES = (Graph, StoreDataset, lambda: StoreDataset().graph(URIRef("urn:g")))


@pytest.mark.parametrize("factory", FACTORIES)
def test_threads_can_be_the_first_to_read_the_prefixes(factory, quick_switches):
    expected = dict(factory().namespaces())
    for _ in range(50):
        graph, found = factory(), []
        jobs = [lambda: found.append(dict(graph.namespaces()))] * 3
        jobs += [lambda: found.append(len(graph.query("ASK {}")))] * 3
        assert in_threads(*jobs) == []
        assert [value for value in found if value != 1] == [expected] * 3
        assert dict(graph.namespaces()) == expected


@pytest.mark.parametrize("factory", FACTORIES)
def test_threads_can_read_and_bind_prefixes(factory, quick_switches):
    graph = factory()
    initial = set(graph.namespaces())

    def bind(name):
        for number in range(200):
            graph.bind(f"{name}{number}", f"urn:{name}{number}:")
            graph.store.bind("same", f"urn:{name}same{number}:")

    def read():
        for _ in range(200):
            assert initial <= set(graph.namespaces())

    assert in_threads(lambda: bind("a"), lambda: bind("b"), read, read) == []
    names = dict(graph.namespaces())
    assert len(names) == len(initial) + 401
    assert all(names[f"b{number}"] == URIRef(f"urn:b{number}:") for number in range(200))


def test_a_first_read_waits_for_a_commit_and_other_reads_do_not():
    graph = Graph()
    namespaces = graph.store._namespaces
    prepared = namespaces.prepare_replacement(NamespaceBindings([("new", URIRef("urn:new:"))]))
    namespaces.reserve_replacement(prepared, namespaces.revision)
    found = []
    reader = Thread(target=lambda: found.append(dict(graph.namespaces())))
    reader.start()
    reader.join(0.05)
    assert reader.is_alive() and not found
    assert in_threads(namespaces.copy, namespaces.items, lambda: namespaces.prefix("urn:a:")) == []
    namespaces.publish_replacement(prepared)
    reader.join(3)
    assert found[0]["new"] == URIRef("urn:new:")
    assert "owl" in found[0]


def test_a_thread_does_not_wait_for_its_own_commit():
    """A finalizer can run in the middle of a commit."""
    graph = Graph()
    namespaces = graph.store._namespaces
    prepared = namespaces.prepare_replacement(NamespaceBindings())
    namespaces.reserve_replacement(prepared, namespaces.revision)
    with pytest.raises(RuntimeError, match="busy"):
        dict(graph.namespaces())
    namespaces.cancel_replacement(prepared)
    assert "owl" in dict(graph.namespaces())


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
def test_a_commit_keeps_the_prefixes_that_others_bound(factory):
    """The prefixes of the transaction come second, as in two binds after each other."""
    graph, reference = factory(), ReferenceGraph()
    dict(graph.namespaces())
    for name in ("old", "moved", "same"):
        graph.bind(name, f"urn:{name}:")
        reference.bind(name, f"urn:{name}:")

    def other(target):
        target.bind("taken", "urn:other:")
        target.bind("others", "urn:others:")
        target.bind("here", "urn:shared:")

    def own(target):
        target.bind("taken", "urn:own:")  # Gets a number.
        target.bind("moved", "urn:new:", replace=True)
        target.store.bind("moved", URIRef("urn:new:"))  # Changes nothing.
        target.bind("there", "urn:shared:")  # Takes the place of `here`.
        target.bind("owns", "urn:owns:")

    with graph.transaction() as transaction:
        own(transaction)
        other(graph)
        transaction.add((URIRef("urn:s"), URIRef("urn:p"), Literal(1)))
    other(reference)
    own(reference)
    assert dict(graph.namespaces()) == dict(reference.namespaces())
    assert dict(graph.namespaces())["taken1"] == URIRef("urn:own:")
    assert (URIRef("urn:s"), URIRef("urn:p"), Literal(1)) in graph
    with graph.transaction() as transaction:  # Nothing is left over from the first one.
        transaction.bind("later", "urn:later:")
        graph.bind("again", "urn:again:")
    reference.bind("again", "urn:again:"), reference.bind("later", "urn:later:")
    assert dict(graph.namespaces()) == dict(reference.namespaces())


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
def test_a_first_query_outside_an_open_transaction_does_not_stop_it(factory):
    """It binds the initial prefixes, so this needs no second thread."""
    graph = factory()
    everything = "SELECT * { ?s ?p ?o }"
    with graph.transaction() as transaction:
        transaction.update("INSERT DATA { <urn:a> <urn:p> 1 }")
        assert len(graph.query(everything)) == 0
        transaction.update("INSERT DATA { <urn:b> <urn:p> 2 }")
    assert len(graph.query(everything)) == 2
    assert "owl" in dict(graph.namespaces())


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
def test_an_error_keeps_the_prefixes_of_others_only(factory):
    graph = factory()
    with pytest.raises(ZeroDivisionError):
        with graph.transaction() as transaction:
            transaction.bind("own", "urn:own:")
            transaction.add((URIRef("urn:s"), URIRef("urn:p"), Literal(1)))
            graph.bind("other", "urn:other:")
            1 / 0
    assert len(graph) == 0
    names = dict(graph.namespaces())
    assert names["other"] == URIRef("urn:other:") and "own" not in names


def bind_other(graph):
    """Bind a prefix, which fails while another thread commits (ADR 0064)."""
    for _ in range(10_000):
        try:
            return graph.bind("other", "urn:other:")
        except RuntimeError as cause:
            assert "busy" in str(cause)
            sleep(0)
    raise AssertionError("The commit did not end")


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
@pytest.mark.parametrize(
    "data", ("", "<urn:own:a> <urn:own:b> { <urn:own:c> <urn:own:d> <urn:own:e> } . ")
)
def test_threads_can_read_and_bind_during_a_parse(factory, data, quick_switches):
    """With and without a formula: that has its own way to take the prefixes."""
    initial = dict(factory().namespaces())
    for number in range(30):
        graph = factory()
        document = f"@prefix own{number}: <urn:own:> . {data} own{number}:s own{number}:p 1 ."
        errors = in_threads(
            lambda: graph.parse(data=document, format="n3" if data else "turtle"),
            lambda: dict(graph.namespaces()),
            # A reader of the statements can fail while the first formula moves the graph.
            lambda: dict(graph.namespaces()) if data else graph.serialize(format="turtle"),
            lambda: bind_other(graph),
        )
        assert errors == []
        assert (URIRef("urn:own:s"), URIRef("urn:own:p"), Literal(1)) in graph
        assert dict(graph.namespaces()) == {
            **initial,
            f"own{number}": URIRef("urn:own:"),
            "other": URIRef("urn:other:"),
        }
