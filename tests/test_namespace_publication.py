"""Prepare namespace allocations and reserve publication before native commit."""

import sys
from io import BytesIO
from itertools import product
from threading import Barrier, Event, Thread
from time import sleep

import pytest
from rdflib import BNode, Literal, URIRef, plugin
from rdflib import Graph as ReferenceGraph
from rdflib.namespace import NamespaceManager
from rdflib.parser import Parser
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
    mapping, calls = fail_copy(getattr(identity, field), failure, fail_at=2)
    setattr(identity, field, mapping)

    with pytest.raises(RuntimeError) as caught:
        with owner.transaction() as pending:
            add_pending(pending)

    assert caught.value is failure
    assert len(calls) == 2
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
    staged = namespaces.stage()
    namespaces.reserve(staged)
    try:
        resume.set()
        thread.join(3)
        assert not thread.is_alive()
        assert len(failures) == 1 and isinstance(failures[0], RuntimeError)
        namespaces.publish(staged)
    finally:
        namespaces.release(staged)
        resume.set()
        thread.join(3)
    assert namespaces.namespace("competing") is None


def test_two_map_snapshot_excludes_concurrent_mutation_and_publication():
    namespaces = NamespaceBindings([("before", URIRef("urn:before:"))])
    staged = namespaces.stage()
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
        namespaces.reserve(staged)
        namespaces.release(staged)

    for change in (reserve, lambda: namespaces.bind("during", "urn:during:")):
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
    assert [dict(copy.items()) for copy in copied] == [{"before": URIRef("urn:before:")}] * 2
    assert namespaces.namespace("during") == URIRef("urn:during:")


def test_only_the_owner_of_a_reservation_can_end_it():
    namespaces = NamespaceBindings()
    staged, other = namespaces.stage(), namespaces.stage()
    staged.bind("staged", "urn:staged:")
    namespaces.reserve(staged)
    try:
        with pytest.raises(RuntimeError, match="does not own"):
            namespaces.publish(other)
        namespaces.release(other)
        with pytest.raises(RuntimeError, match="busy"):
            namespaces.reserve(other)
        with pytest.raises(RuntimeError, match="busy"):
            namespaces.bind("blocked", "urn:blocked:")
    finally:
        namespaces.release(staged)
    assert namespaces.items() == ()
    with pytest.raises(RuntimeError, match="does not own"):
        namespaces.publish(staged)
    namespaces.bind("released", "urn:released:")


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
    staged = namespaces.stage()
    staged.bind("new", "urn:new:")
    namespaces.reserve(staged)
    found = []
    reader = Thread(target=lambda: found.append(dict(graph.namespaces())))
    reader.start()
    reader.join(0.05)
    assert reader.is_alive() and not found
    assert in_threads(namespaces.copy, namespaces.items, lambda: namespaces.prefix("urn:a:")) == []
    namespaces.publish(staged)
    reader.join(3)
    assert found[0]["new"] == URIRef("urn:new:")
    assert "owl" in found[0]


def test_a_thread_does_not_wait_for_its_own_commit():
    """A finalizer can run in the middle of a commit."""
    graph = Graph()
    namespaces = graph.store._namespaces
    staged = namespaces.stage()
    namespaces.reserve(staged)
    with pytest.raises(RuntimeError, match="busy"):
        dict(graph.namespaces())
    namespaces.release(staged)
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


CALLS = tuple(
    (prefix, namespace, override, replace)
    for prefix in ("a", "owl")
    for namespace in ("urn:1:", "urn:2:")
    for override, replace in ((True, False), (True, True), (False, False))
)


@pytest.mark.parametrize("first_read", (False, True))
def test_a_merge_gives_the_same_as_the_calls_after_each_other(first_read):
    """Every pair of binds in a transaction, next to every bind or first read outside it."""
    outsides = [()] if first_read else [(call,) for call in CALLS]
    for before, inside, outside in product((None, CALLS[0]), product(CALLS, repeat=2), outsides):
        graph, reference = Graph(), ReferenceGraph()
        if before is not None:
            graph.bind(*before), reference.bind(*before)
        with graph.transaction() as transaction:
            for call in inside:
                transaction.bind(*call)
            for target in (graph, reference):
                dict(target.namespaces())
                for call in outside:
                    target.bind(*call)
        own = NamespaceManager(reference, "none")
        for call in inside:
            own.bind(*call)
        case = before, inside, outside
        assert dict(graph.namespaces()) == dict(reference.namespaces()), case


def test_a_merge_repeats_the_prefixes_of_each_document():
    graph = Graph()
    with graph.transaction() as transaction:
        for number in (1, 2):
            transaction.parse(data=f"@prefix ex: <urn:{number}:> .", format="turtle")
        graph.bind("ex", "urn:2:")
    names = dict(graph.namespaces())
    assert (names["ex"], names["ex1"]) == (URIRef("urn:2:"), URIRef("urn:1:"))
    assert "ex11" not in names


class ReadingParser(Parser):
    """A parser of a user: it reads the document, and binds one prefix."""

    def parse(self, source, sink, **_):
        source.getByteStream().read()
        sink.bind("ex", "urn:ex:")


@pytest.mark.parametrize("factory", (Graph, StoreDataset))
@pytest.mark.parametrize("format", ("turtle", "registered"))
def test_a_parse_binds_the_initial_prefixes_only_for_the_first_use(factory, format, monkeypatch):
    """Another thread uses the graph while the document is read."""
    registered = plugin.Plugin("registered", Parser, __name__, "ReadingParser")
    monkeypatch.setitem(plugin._plugins, ("registered", Parser), registered)
    monkeypatch.setattr(registered, "getClass", lambda: ReadingParser)
    owl = dict(ReferenceGraph().namespaces())["owl"]
    graph = factory()
    first = graph.default_graph if factory is StoreDataset else graph

    class Document(BytesIO):
        def read(self, *args):
            first.bind("mine", owl)
            return super().read(*args)

    graph.parse(Document(b"@prefix ex: <urn:ex:> ."), format=format)
    names = dict(first.namespaces())
    assert names["mine"] == owl and "owl" not in names
    assert names["ex"] == URIRef("urn:ex:") and "rdf" in names


def test_a_new_graph_on_the_store_of_a_transaction_binds_the_initial_prefixes():
    """As in RDFLib, also if the graph of the transaction has got them meanwhile."""
    owl = dict(ReferenceGraph().namespaces())["owl"]
    names = []
    for kind in (ReferenceGraph, Graph):
        graph = kind()
        if kind is Graph:
            with graph.transaction() as transaction:
                Graph(store=transaction.store).namespace_manager
                graph.bind("mine", owl)
        else:
            graph.bind("mine", owl)
            ReferenceGraph(store=graph.store).namespace_manager
        names.append(dict(graph.namespaces()))
    assert names[0] == names[1] and names[0]["owl"] == owl


def test_the_second_of_two_first_readers_gets_the_manager_of_the_first():
    """Both threads have seen that the graph has none. The first one is ready."""
    graph = Graph()
    namespaces = graph.store._namespaces
    first = namespaces.manage(graph)
    revision = namespaces.revision
    assert namespaces.manage(graph) is first is graph.namespace_manager
    assert namespaces.revision == revision


def test_a_change_inside_a_change_fails():
    """A signal handler or finalizer can ask for it. A read is allowed there."""
    namespaces = NamespaceBindings([("before", URIRef("urn:before:"))])
    with namespaces._guard:
        with pytest.raises(RuntimeError, match="busy"):
            namespaces.bind("inside", "urn:inside:")
        assert namespaces.items() == (("before", URIRef("urn:before:")),)
        assert namespaces._guard._is_owned()


def test_a_lock_that_a_signal_leaves_held_is_given_back():
    """CPython 3.14 can raise between taking the lock of a `with` and protecting it."""

    class Interrupted:
        def __init__(self, guard):
            self.guard = guard
            self._is_owned, self.release = guard._is_owned, guard.release

        def __enter__(self):
            self.guard.acquire()
            raise KeyboardInterrupt

        def __exit__(self, *_):
            raise AssertionError("The `with` never started")

    namespaces = NamespaceBindings()
    guard = namespaces._guard
    for call in (namespaces.items, namespaces.stage, lambda: namespaces.bind("a", "urn:a:")):
        namespaces._guard = Interrupted(guard)
        with pytest.raises(KeyboardInterrupt):
            call()
        assert not guard._is_owned()
    with guard:  # A read inside a change leaves the lock to the change.
        with pytest.raises(KeyboardInterrupt):
            namespaces.items()
        assert guard._is_owned()
        guard.release()


def test_equal_calls_share_one_record():
    owner = NamespaceBindings()
    staged = owner.stage()
    for number in range(5_000):
        staged.bind("ex", f"urn:{number % 3}:")
    assert len({id(call) for call in staged._calls}) < 2 * staged._FIRST_LIMIT + 1_000
    owner.bind("other", "urn:other:")
    owner.take(staged)
    assert dict(owner.items()) == {"other": URIRef("urn:other:"), "ex": URIRef("urn:1:")}


def at_each_line(run, act):
    """Run it again and again, and `act` before the next line of the prefix table each time.

    A signal handler or finalizer can do so. The line of a `with` comes twice: before it takes
    its lock, and at its end while it still has it. An interrupt at the second is like one that
    CPython 3.14 lets in just after the lock is taken: the `with` does not give it back.
    """
    previous, place = sys.gettrace(), 0
    while True:
        place += 1
        left = place

        def trace(frame, event, _):
            nonlocal left
            if not frame.f_code.co_filename.endswith(
                ("_namespaces.py", "_ownership.py", "graph.py")
            ):
                return None
            if event == "line":
                left -= 1
                if left == 0:
                    act()
            return trace

        graph = Graph()
        sys.settrace(trace)
        try:
            run(graph)
        except (KeyboardInterrupt, RuntimeError):
            pass
        finally:
            sys.settrace(previous)
        if left > 0:
            assert place > 5
            return
        yield graph


def commit(graph):
    with graph.transaction() as transaction:
        transaction.bind("own", "urn:own:")


def commit_and_merge(graph):
    with graph.transaction() as transaction:
        transaction.bind("own", "urn:own:")
        graph.bind("other", "urn:other:")


def parse(graph):
    graph.parse(data="@prefix own: <urn:own:> .", format="turtle")


def first_read(graph):
    graph.namespace_manager


def bind_and_read(graph):
    graph.store.bind("own", URIRef("urn:own:"))
    dict(graph.store.namespaces())


@pytest.mark.parametrize("run", (commit, commit_and_merge, parse, first_read, bind_and_read))
def test_an_interrupt_leaves_nothing_that_others_wait_for(run):
    def interrupt():
        raise KeyboardInterrupt

    for graph in at_each_line(run, interrupt):
        found = []

        def use(graph=graph, found=found):
            dict(graph.namespaces())
            graph.bind("later", "urn:later:")
            found.append(dict(graph.namespaces())["later"])

        thread = Thread(target=use, daemon=True)
        thread.start()
        thread.join(10)
        assert found == [URIRef("urn:later:")]


@pytest.mark.parametrize("run", (commit, commit_and_merge, parse))
def test_a_bind_in_the_middle_of_a_commit_stays_or_fails(run):
    """By a signal handler or finalizer of the thread that commits."""
    current, bound, failed = [], [], []

    def bind():
        try:
            current[0].store.bind("signal", URIRef("urn:signal:"))
            bound.append(True)
        except RuntimeError as cause:
            assert "busy" in str(cause)
            failed.append(cause)

    def start(graph):
        current[:], bound[:] = [graph], []
        run(graph)

    for graph in at_each_line(start, bind):
        names = dict(graph.store.namespaces())
        assert names["own"] == URIRef("urn:own:")
        assert ("signal" in names) == bool(bound)
    assert failed
