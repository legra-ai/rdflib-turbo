"""What works in a process that was forked after, or during, native work.

Each program runs in a process of its own with a time limit, and so does each child in it: without
the fixes a child ended with signal 5 on macOS, or waited forever. If a program or a child takes
too long, the failure says which child, for how long, and what each process was doing.
"""

import contextlib
import os
import re
import signal
import subprocess
import sys
import tempfile
import textwrap
import time

import pytest

pytestmark = pytest.mark.skipif(not hasattr(os, "fork"), reason="Only where a process can fork")

COMMON = """
import faulthandler, gc, os, signal, sys, threading, time

# Children inherit this. It writes the Python stacks, also while native code waits.
faulthandler.register(signal.SIGUSR1)

from rdflib import Literal, URIRef
from rdflib.plugins.sparql.operators import register_custom_function
from rdflib_turbo import Graph, Store

u = URIRef("urn:x:a")
DATA = "<urn:a> <urn:b> 1 ."
INSERT = "INSERT DATA { <urn:a> <urn:b> 1 }"
CALL = "INSERT { ?s <urn:n> ?n } WHERE { ?s ?p ?o BIND(<urn:f:f>(?o) AS ?n) }"

def tell(name, step):
    "For the test that waits for this program: see `_run`."
    os.write(2, f"\\nchild {name}: {step}\\n".encode())

def some(most, seconds=10):
    "Numbers for children that start while threads work: at least five, whatever that takes."
    end = time.monotonic() + seconds
    for number in range(most):
        if number >= 5 and time.monotonic() > end:
            return
        yield number

def child(name, action):
    "Run the action in a forked child, which must end by itself and without an error."
    tell(name, "forking")
    begun = time.monotonic()
    process = os.fork()
    if not process:
        signal.alarm(20)
        code = 1
        try:
            action()
            sys.stderr.flush()
            code = 0
        except BaseException:
            import traceback
            traceback.print_exc()
            sys.stderr.flush()
        finally:
            os._exit(code)
    forked = time.monotonic()
    tell(name, f"pid {process}, forked in {forked - begun:.2f} seconds")
    status = os.waitpid(process, 0)[1]
    tell(name, f"ended with {status} after {time.monotonic() - forked:.2f} seconds")
    assert status == 0, (name, status)

def never_crashes(action):
    "A lock that another thread holds during the fork stays locked: the child may wait for it."
    process = os.fork()
    if not process:
        signal.alarm(3)
        code = 1
        try:
            action()
            code = 0
        finally:
            os._exit(code)
    status = os.waitpid(process, 0)[1]
    assert status in (0, signal.SIGALRM), status

def refused(action):
    try:
        action()
    except RuntimeError as error:
        assert "process that opened it" in str(error), error
    else:
        raise AssertionError("There was no error")

def parse(count=1):
    lines = "\\n".join(f"<urn:s:{i}> <urn:p> {i} ." for i in range(count))
    assert len(Graph().parse(data=lines, format="turtle")) == count

def transaction():
    with Store() as store:
        with store.transaction() as writer:
            writer.parse(data=DATA)
            writer.update(INSERT)
            assert len(writer) == 1
        assert len(store) == 1

def abort():
    with Store() as store:
        try:
            with store.transaction() as writer:
                writer.update(INSERT)
                raise KeyError
        except KeyError:
            assert len(store) == 0

def query():
    graph = Graph()
    graph.update(INSERT)
    assert len(list(graph.query("SELECT * { ?s ?p ?o }"))) == 1

def calls():
    register_custom_function(URIRef("urn:f:f"), lambda value: Literal(int(value) + 1), override=True)
    with Store() as store:
        store.parse(data=DATA)
        with store.transaction() as writer:
            writer.update(CALL)
        assert len(store) == 2

ACTIONS = [parse, lambda: parse(20_000), transaction, abort, query, calls]

def shared(seconds):
    "Threads that read and write one store, so that they wait for its locks."
    store = Store()
    end = time.monotonic() + seconds
    def write():
        number = 0
        while time.monotonic() < end:
            number += 1
            store.update(f"INSERT DATA {{ <urn:a> <urn:b> {number} }}")
    def read():
        while time.monotonic() < end:
            len(store)
            store.query("ASK { ?s ?p 1 }")
    threads = [threading.Thread(target=use) for use in (write, read, read, read, read, read)]
    for thread in threads:
        thread.start()
    read()
    for thread in threads:
        thread.join()

def all_work():
    for number, action in enumerate(ACTIONS):
        action()

def each_in_a_child():
    for number, action in enumerate(ACTIONS):
        child(number, action)
"""

PROGRAMS = {
    "nothing-before": "each_in_a_child()",
    "after-a-parse": "parse(); each_in_a_child(); parse()",
    "after-transactions": """
        for _ in range(50):
            transaction()
            calls()
        each_in_a_child()
        all_work()
        """,
    "after-waiting-in-threads": """
        threads = [threading.Thread(target=all_work) for _ in range(4)]
        for thread in threads:
            thread.start()
        all_work()
        for thread in threads:
            thread.join()
        def threads_in_the_child():
            again = [threading.Thread(target=all_work) for _ in range(4)]
            for thread in again:
                thread.start()
            all_work()
            for thread in again:
                thread.join()
        child("threads", threads_in_the_child)
        """,
    "threads-that-share-a-store": """
        # The locks of the store had the same fault as the channels, without any transaction.
        shared(2)
        for number in range(20):
            child(number, lambda: shared(0.5))
        """,
    "two-generations": """
        parse()
        def generation():
            all_work()
            each_in_a_child()
            all_work()
        child("first", generation)
        all_work()
        """,
    "in-a-transaction": """
        with Store() as store:
            store.parse(data=DATA)
            with store.transaction() as writer:
                writer.update("INSERT DATA { <urn:a> <urn:b> 2 }")
                for command in (
                    lambda: len(writer),
                    lambda: writer.update(INSERT),
                    lambda: writer.parse(data=DATA),
                    lambda: writer.query("ASK {}"),
                    lambda: writer.serialize(),
                    lambda: writer.infer(),
                    lambda: writer._native.commit(),
                    lambda: store.update(INSERT),
                    lambda: store.parse(data=DATA),
                    lambda: store.transaction().__enter__(),
                ):
                    # The second time too, and also in the child of a child.
                    def commands():
                        refused(command)
                        refused(command)
                        child("grandchild", lambda: refused(command))
                    child("command", commands)
                def reads():
                    assert len(store) == 1
                    assert len(list(store.query("SELECT * { ?s ?p ?o }"))) == 1
                    all_work()
                child("reads", reads)
                def lets_go():
                    global writer, store
                    writer._native.rollback()
                    refused(lambda: len(writer))
                    store.close()
                    del writer, store
                    gc.collect()
                    all_work()
                child("lets go", lets_go)
                assert len(writer) == 2
            assert len(store) == 2
            child("afterwards", lambda: store.update("INSERT DATA { <urn:a> <urn:b> 3 }"))
            assert len(store) == 2
        """,
    "in-a-transaction-of-a-graph": """
        graph = Graph()
        graph.add((u, u, Literal(1)))
        with graph.transaction() as writer:
            writer.add((u, u, Literal(2)))
            child("add", lambda: refused(lambda: writer.add((u, u, Literal(3)))))
            child("graph", lambda: refused(lambda: graph.add((u, u, Literal(3)))))
            child("read", lambda: len(graph) == 1 or 1 / 0)
            child("work", all_work)
        assert len(graph) == 2
        """,
    "leaves-the-block": """
        def leave(kind):
            store = Store()
            with store.transaction() as writer:
                writer.update(INSERT)
                if os.fork():
                    assert os.wait()[1] == 0, kind
                    assert len(writer) == 1
                else:
                    signal.alarm(20)
                    if kind == "exit":
                        # The interpreter ends as always, with the transaction still there.
                        sys.exit(0)
                    raise KeyError(kind)
            assert len(store) == 1
        leave("exit")
        try:
            leave("error")
        except KeyError:
            # Rolling back is no error, so the caller sees the exception of the block.
            os._exit(0)
        """,
    "commits-in-the-child": """
        store = Store()
        parent = os.getpid()
        def block():
            with store.transaction() as writer:
                writer.update(INSERT)
                if os.fork():
                    assert os.wait()[1] == 0
                else:
                    signal.alarm(20)
        if os.getpid() == parent:
            try:
                block()
            except RuntimeError as error:
                assert os.getpid() != parent and "process that opened it" in str(error)
                sys.exit(0)
        assert os.getpid() == parent and len(store) == 1
        """,
    "in-a-function": """
        parent = os.getpid()
        def forks(value):
            if os.getpid() == parent and not os.fork():
                signal.alarm(20)
            elif os.getpid() == parent:
                assert os.wait()[1] == 0
            return Literal(int(value) + 1)
        register_custom_function(URIRef("urn:f:f"), forks)
        store = Store()
        store.parse(data=DATA)
        with store.transaction() as writer:
            try:
                writer.update(CALL)
            except RuntimeError as error:
                # The evaluation goes on in the parent only.
                assert os.getpid() != parent and "process that opened it" in str(error), error
                refused(lambda: len(writer))
                all_work()
                sys.exit(0)
            assert os.getpid() == parent
        assert len(store) == 2
        """,
    "during-the-first-use-in-another-thread": """
        # The import has taken the lock of a first use already, so this child doesn't wait for it.
        thread = threading.Thread(target=transaction)
        thread.start()
        child("own store", transaction)
        thread.join()
        """,
    "while-another-thread-works": """
        transaction()
        stop = threading.Event()
        def work():
            while not stop.is_set():
                transaction()
        thread = threading.Thread(target=work)
        thread.start()
        try:
            for _ in range(40):
                never_crashes(transaction)
        finally:
            stop.set()
            thread.join()
        """,
    "while-threads-query": """
        # All queries share a cache of plans. A child waited for ever for its lock.
        store = Store()
        store.parse(data=DATA)
        stop = threading.Event()
        def work(name):
            number = 0
            while not stop.is_set():
                number += 1
                store.query(f"SELECT ?s {{ ?s <urn:{name}:{number}> ?o FILTER(?o > 1) }}")
        threads = [threading.Thread(target=work, args=(name,)) for name in range(8)]
        for thread in threads:
            thread.start()
        def own():
            with Store() as own:
                own.parse(data=DATA)
                for number in range(20):
                    assert own.query("ASK { <urn:a> <urn:b> 1 }")
        try:
            for number in some(100):
                child(number, own)
        finally:
            stop.set()
            for thread in threads:
                thread.join()
        """,
    "multiprocessing": """
        import multiprocessing
        parse()
        for method in ("fork", "spawn"):
            context = multiprocessing.get_context(method)
            with context.Pool(2) as pool:
                assert pool.map(len, [[1], [1, 2]], chunksize=1) == [1, 2]
            process = context.Process(target=exec, args=(COMMON + "\\nall_work()", {}))
            process.start()
            process.join(60)
            assert process.exitcode == 0, (method, process.exitcode)
        with Store() as store, store.transaction() as writer:
            writer.update(INSERT)
            process = multiprocessing.get_context("fork").Process(target=all_work)
            process.start()
            process.join(60)
            assert process.exitcode == 0
        assert len(Graph().parse(data=DATA)) == 1
        """,
}


def _processes(group):
    """Each process of a group with its parent, age and state."""
    listed = subprocess.run(
        ["ps", "-A", "-o", "pid=,pgid=,ppid=,etime=,stat="], capture_output=True, text=True
    ).stdout
    rows = [line.split() for line in listed.splitlines()]
    return [(int(row[0]), " ".join(row[2:])) for row in rows if row[1] == str(group)]


def _stacks(group):
    """What each process of a group is doing. Their Python stacks go to their own output."""
    found = []
    for process, about in _processes(group):
        found.append(f"process {process} (parent, age, state: {about})")
        # It can end meanwhile.
        with contextlib.suppress(OSError):
            if sys.platform == "darwin":
                command = ["sample", str(process), "1", "-mayDie"]
                sampled = subprocess.run(command, capture_output=True, text=True).stdout
                # The rest lists the libraries.
                found.append(sampled.partition("Binary Images:")[0])
            else:
                for thread in os.listdir(f"/proc/{process}/task"):
                    with open(f"/proc/{process}/task/{thread}/wchan") as waits:
                        found.append(f"thread {thread} waits in {waits.read()}")
            os.kill(process, signal.SIGUSR1)
            time.sleep(0.5)
    return "\n".join(found)


def _run(program, *arguments, limit=150, slow=15):
    """Run a program with children, which must end without an error.

    A child has an alarm after 20 seconds, but only once it runs: a hang in the fork itself is
    seen here. So what a slow child does is written down before that alarm. Gives the output.
    """
    command = [sys.executable, "-W", "ignore", "-c", program, *arguments]
    with tempfile.TemporaryFile("w+") as output:
        begun = changed = time.monotonic()
        # A group of its own, because a program that hangs can have children.
        process = subprocess.Popen(
            command, stdout=output, stderr=output, text=True, start_new_session=True
        )
        size, stacks = 0, []
        while process.poll() is None:
            time.sleep(0.05)
            now = time.monotonic()
            late = now - begun > limit
            if os.fstat(output.fileno()).st_size != size:
                size, changed = os.fstat(output.fileno()).st_size, now
            elif now - changed > slow and not late:
                output.seek(0)
                steps = re.findall(r"^child .*", output.read(), re.M)
                if steps and "ended" not in steps[-1]:
                    stacks.append(f"{steps[-1]}: {slow} seconds later\n{_stacks(process.pid)}")
                size, changed = os.fstat(output.fileno()).st_size, time.monotonic()
            if late:
                stacks.append(f"no end after {limit} seconds\n{_stacks(process.pid)}")
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
        output.seek(0)
        said = output.read()
    ended = len(re.findall(r"^child .*: ended", said, re.M))
    children = "1 child" if ended == 1 else f"{ended} children"
    assert process.returncode == 0, "\n".join([f"{children} had ended", *stacks, said])
    return said


@pytest.mark.parametrize("name", PROGRAMS)
def test_a_forked_child_works_or_gets_an_error(name):
    _run(f"{COMMON}\nCOMMON = {COMMON!r}\n{textwrap.dedent(PROGRAMS[name])}")


FIRST_USES = """
import sys

from rdflib_turbo import Store

before = set(sys.modules)
with Store() as store:
    store.parse(data="<urn:a> <urn:b> 1 .")
    assert store.query("ASK { ?s ?p ?o }")
    assert len(list(store.query("SELECT ?s { ?s ?p ?o }"))) == 1
    store.update("INSERT DATA { <urn:a> <urn:b> 2 }")
    with store.transaction() as writer:
        writer.update("INSERT DATA { <urn:a> <urn:b> 3 }")
    store.infer(inference="rdfs")
    store.serialize()
late = [name for name in set(sys.modules) - before if name.startswith("rdflib_turbo")]
assert not late, late
"""


def test_the_first_uses_of_a_store_import_no_module_of_ours():
    # A child that is forked while another thread imports a module waits for that import forever.
    ran = subprocess.run(
        [sys.executable, "-W", "ignore", "-c", FIRST_USES],
        capture_output=True,
        text=True,
        timeout=150,
    )
    assert ran.returncode == 0, ran.stderr


DISK = """
import subprocess

from rdflib_turbo import Dataset

path = sys.argv[1]
S, P = URIRef("urn:s"), URIRef("urn:p")
SHAPES = '''
@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <urn:> .
ex:shape a sh:NodeShape ; sh:targetSubjectsOf ex:p ;
    sh:rule [ a sh:TripleRule ; sh:subject sh:this ; sh:predicate ex:q ; sh:object 1 ] .
'''

def shacl(target, inplace):
    from rdflib_turbo._native import SharedShapes
    from rdflib_turbo._native import shacl as native

    policies = {
        "_policy": native._REGEX_POLICY,
        "_comparison_policy": native._VALUE_COMPARISON_POLICY,
    }
    with target._validate_shared_shapes(SharedShapes(SHAPES, True, [], **policies), "{}", inplace):
        pass

def insert(store, number):
    store.update(f"INSERT DATA {{ <urn:s> <urn:p> {number} }}")

def numbers(store):
    return sorted(int(row[0]) for row in store.query("SELECT ?o { <urn:s> <urn:p> ?o }"))

def elsewhere(action):
    try:
        found = action()
    except Exception as error:
        # With a transaction that is still open, the error is about that.
        said = str(error)
        named = "opened by another process" in said and "Store.read_only" in said
        assert named or "process that opened it" in said, repr(error)
    else:
        raise AssertionError(f"There was no error, but {found!r}")

IN_ANOTHER_PROCESS = '''
import sys
from rdflib_turbo import Store
with Store(sys.argv[1]) as store:
    print(*sorted(int(row[0]) for row in store.query("SELECT ?o { ?s ?p ?o }")))
'''

def another_process(name):
    "What a process that was never forked from this one finds, or None if it can't open it."
    command = [sys.executable, "-W", "ignore", "-c", IN_ANOTHER_PROCESS, name]
    ran = subprocess.run(command, capture_output=True, text=True, timeout=60)
    if ran.returncode:
        assert "lock" in ran.stderr.lower(), ran.stderr
        return None
    return [int(number) for number in ran.stdout.split()]

def goes_on(store, expected, name=path):
    "After the child: the lock is still there, and the parent's statements are all there is."
    assert another_process(name) is None
    insert(store, 1_000_001)
    insert(store, 1_000_002)
    store.close()
    found = another_process(name)
    assert found == [*expected, 1_000_001, 1_000_002], (len(found), found[:9], found[-9:])

def cannot_open(name=path):
    try:
        Store(name)
    except Exception as error:
        assert "lock" in str(error).lower(), repr(error)
    else:
        raise AssertionError("Two processes have opened one store")

def ends(name, action):
    "The child ends as every program does, with the store of its parent still open."
    process = os.fork()
    if not process:
        signal.alarm(20)
        action()
        sys.exit(0)
    status = os.waitpid(process, 0)[1]
    assert status == 0, (name, status)

def writes(store):
    graph = Graph(store=store)
    dataset = Dataset(store=store)
    for write in (
        lambda: insert(store, 9),
        lambda: store.update("DELETE WHERE { ?s ?p ?o }"),
        lambda: store.update("CLEAR ALL"),
        lambda: store.parse(data=DATA),
        lambda: store.transaction().__enter__(),
        lambda: store.infer(),
        lambda: shacl(store, True),
        lambda: graph.add((S, P, Literal(9))),
        lambda: graph.addN([(S, P, Literal(9), graph)]),
        lambda: graph.remove((S, P, None)),
        lambda: graph.set((S, P, Literal(9))),
        lambda: graph.parse(data=DATA),
        lambda: graph.update(INSERT),
        lambda: graph.transaction().__enter__(),
        lambda: dataset.infer(),
        lambda: shacl(dataset, True),
        lambda: dataset.add((S, P, Literal(9))),
        lambda: dataset.graph(u).add((S, P, Literal(9))),
        lambda: dataset.remove((S, P, None)),
        lambda: dataset.remove_graph(u),
        lambda: dataset.parse(data=DATA),
        lambda: dataset.update(INSERT),
    ):
        yield write

def reads(store):
    graph = Graph(store=store)
    dataset = Dataset(store=store)
    for read in (
        lambda: len(store),
        lambda: numbers(store),
        lambda: store.query("ASK { ?s ?p ?o }"),
        lambda: store.serialize(),
        lambda: shacl(store, False),
        lambda: shacl(dataset, False),
        lambda: len(graph),
        lambda: list(graph),
        lambda: (S, P, Literal(1)) in graph,
        lambda: graph.value(S, P),
        lambda: graph.serialize(),
        lambda: list(graph.query("SELECT * { ?s ?p ?o }")),
        lambda: list(dataset.quads()),
        lambda: list(dataset.graphs()),
    ):
        yield read
"""

DISK_PROGRAMS = {
    "one-update-in-the-child": """
        for later in range(4):
            name = f"{path}-{later}"
            store = Store(name)
            insert(store, 0)
            child("update", lambda: elsewhere(lambda: insert(store, 100)))
            for number in range(later):
                insert(store, number + 1)
            goes_on(store, list(range(later + 1)), name)
        """,
    "every-write": """
        store = Store(path)
        insert(store, 1)
        def all_writes():
            for write in writes(store):
                # A second attempt could wait forever for the first.
                elsewhere(write)
                elsewhere(write)
        ends("writes", all_writes)
        goes_on(store, [1])
        """,
    "every-read": """
        store = Store(path)
        insert(store, 1)
        def all_reads():
            for read in reads(store):
                elsewhere(read)
        ends("reads", all_reads)
        assert numbers(store) == [1]
        goes_on(store, [1])
        """,
    "a-result-of-before": """
        store = Store(path)
        store.parse(data="\\n".join(f"<urn:s> <urn:p> {n} ." for n in range(5000)))
        graph = Dataset(store=store)
        rows = iter(store.query("SELECT ?o { <urn:s> <urn:p> ?o }"))
        triples = graph.triples((None, None, None))
        next(rows), next(triples)
        def lets_go():
            global rows, triples
            for started in (rows, triples):
                # What the parent has read ahead is there, and then there is an error.
                try:
                    assert len(list(started)) == 4999
                except Exception as error:
                    assert "another process" in str(error), repr(error)
            del rows, triples, started
            gc.collect()
        ends("results", lets_go)
        assert len(list(rows)) == len(list(triples)) == 4999
        goes_on(store, list(range(5000)))
        """,
    "closes-or-forgets-the-store": """
        store = Store(path)
        insert(store, 1)
        ends("nothing", lambda: None)
        ends("own work", all_work)
        ends("close", lambda: store.close())
        def forgets():
            global store
            del store
            gc.collect()
        ends("del", forgets)
        def with_block():
            with store:
                pass
        ends("with", with_block)
        cannot = os.fork()
        if not cannot:
            store.close()
            cannot_open()
            os._exit(0)
        assert os.waitpid(cannot, 0)[1] == 0
        goes_on(store, [1])
        ends("closed", lambda: None)
        """,
    "one-writer": """
        read, write = os.pipe()
        answered, answer = os.pipe()
        store = Store(path)
        insert(store, 1)
        process = os.fork()
        if not process:
            signal.alarm(30)
            for name in (path, path + "/", path + "/../" + os.path.basename(path)):
                cannot_open(name)
            os.write(answer, b"1")
            os.read(read, 1)
            # The parent has closed it, so this process can open it now, and only this one.
            with Store(path) as own:
                assert numbers(own) == [1, 2]
                insert(own, 3)
                os.write(answer, b"2")
                os.read(read, 1)
                insert(own, 4)
            sys.exit(0)
        os.read(answered, 1)
        # The child has tried it, and the lock of the parent is still there.
        ends("another child", cannot_open)
        assert another_process(path) is None
        insert(store, 2)
        store.close()
        os.write(write, b"1")
        os.read(answered, 1)
        cannot_open()
        os.write(write, b"2")
        assert os.waitpid(process, 0)[1] == 0
        goes_on(Store(path), [1, 2, 3, 4])
        """,
    "another-store-in-the-child": """
        store = Store(path)
        insert(store, 1)
        def own(name):
            # More than one buffer of RocksDB, so its background threads have work.
            with Store(name) as own:
                for part in range(3):
                    lines = (f"<urn:{part}:{n}> <urn:p> '{n * 'x' }' ." for n in range(3000))
                    own.parse(data="\\n".join(lines))
                assert len(own) == 9000
            with Store(name) as own:
                assert len(own) == 9000
                insert(own, 1)
            # The child has a list of its own of the directories that are open. This store is so
            # small that RocksDB writes no file while its path leads nowhere.
            small = name + "-small"
            with Store(small) as own:
                insert(own, 1)
            with Store(small) as own:
                os.rename(small, small + "-moved")
                os.symlink(small + "-moved", small)
                cannot_open(small)
                cannot_open(small + "-moved")
                insert(own, 2)
        def generations():
            own(path + "-child")
            ends("grandchild", lambda: own(path + "-grandchild"))
        ends("child", generations)
        own(path + "-parent")
        goes_on(store, [1])
        """,
    "read-only": """
        store = Store(path)
        store.parse(data="\\n".join(f"<urn:s> <urn:p> {n} ." for n in range(3000)))
        store.close()
        everything = list(range(3000))
        shared = Store.read_only(path)
        rows = Dataset(store=shared).triples((None, None, None))
        next(rows)
        def uses_it():
            global rows
            for read in [*reads(shared), lambda: list(rows)]:
                elsewhere(read)
            for write in writes(shared):
                try:
                    write()
                except RuntimeError as error:
                    # A write that reads first fails there already.
                    assert "opened read-only" in str(error) or "Store.read_only" in str(error)
                else:
                    raise AssertionError("There was no error")
            with Store.read_only(path) as own:
                assert numbers(own) == everything
                ends("grandchild", lambda: elsewhere(lambda: len(own)))
                assert numbers(own) == everything
            del rows
            gc.collect()
            shared.close()
        children = []
        for _ in range(5):
            children.append(os.fork())
            if not children[-1]:
                signal.alarm(20)
                uses_it()
                sys.exit(0)
        assert numbers(shared) == everything
        assert [os.waitpid(process, 0)[1] for process in children] == [0] * 5
        assert numbers(shared) == everything and len(list(rows)) == 2999
        shared.close()
        goes_on(Store(path), everything)
        """,
    "own-store-while-threads-open-and-close": """
        Store(path).close()
        stop = threading.Event()
        def work(number):
            while not stop.is_set():
                Store.read_only(path).close()
                with Store(f"{path}-{number}") as own:
                    insert(own, number)
        def own(number):
            with Store.read_only(path) as shared:
                assert len(shared) == 0
            with Store(f"{path}-child-{number}") as own:
                insert(own, 1)
                assert numbers(own) == [1]
        threads = [threading.Thread(target=work, args=(number,)) for number in range(4)]
        for thread in threads:
            thread.start()
        try:
            for number in some(100):
                child(number, lambda: own(number))
        finally:
            stop.set()
            for thread in threads:
                thread.join()
        """,
    "own-store-while-threads-end": """
        store = Store(path)
        insert(store, 1)
        stop = threading.Event()
        def starts_others():
            # The first use of a store by a thread, and its end, take a lock of all stores.
            while not stop.is_set():
                other = threading.Thread(target=len, args=(store,))
                other.start()
                other.join()
        def own(number):
            with Store(f"{path}-child-{number}") as own:
                insert(own, 1)
                assert numbers(own) == [1]
        threads = [threading.Thread(target=starts_others) for _ in range(4)]
        for thread in threads:
            thread.start()
        try:
            for number in some(100):
                child(number, lambda: own(number))
        finally:
            stop.set()
            for thread in threads:
                thread.join()
        goes_on(store, [1])
        """,
    "a-thread-that-forks-and-returns": """
        store = Store(path)
        statuses = []
        def forks(number):
            insert(store, number)
            # Only a read gives the thread values of its own in RocksDB.
            assert len(store) == number + 1
            process = os.fork()
            if process:
                statuses.append(os.waitpid(process, 0)[1])
            else:
                # It ends with this thread, which has used the store and isn't the main one.
                signal.alarm(20)
        for number in range(5):
            thread = threading.Thread(target=forks, args=(number,))
            thread.start()
            thread.join()
        assert statuses == [0] * 5, statuses
        goes_on(store, list(range(5)))
        """,
    "read-only-while-threads-query": """
        store = Store(path)
        store.parse(data="\\n".join(f"<urn:s:{n}> <urn:p> {n} ." for n in range(3000)))
        store.close()
        shared = Store.read_only(path)
        stop = threading.Event()
        def ask(store, number):
            number %= 3000
            assert store.query(f"ASK {{ <urn:s:{number}> <urn:p> {number} }}")
        def work(number):
            while not stop.is_set():
                number += 7919
                ask(shared, number)
        threads = [threading.Thread(target=work, args=(number,)) for number in range(8)]
        for thread in threads:
            thread.start()
        def reads_it():
            with Store.read_only(path) as own:
                for number in range(50):
                    ask(own, number)
                assert len(own) == 3000
        try:
            for number in some(100):
                child(number, reads_it)
        finally:
            stop.set()
            for thread in threads:
                thread.join()
        """,
    "in-a-transaction": """
        store = Store(path)
        insert(store, 1)
        with store.transaction() as writer:
            insert(writer, 2)
            def leave():
                refused(lambda: insert(writer, 3))
                elsewhere(lambda: insert(store, 3))
                writer._native.rollback()
            ends("transaction", leave)
            insert(writer, 4)
        goes_on(store, [1, 2, 4])
        """,
    "while-threads-write": """
        store = Store(path)
        stop = threading.Event()
        done = []
        def work():
            while not stop.is_set():
                insert(store, len(done))
                done.append(1)
        thread = threading.Thread(target=work)
        thread.start()
        try:
            for number in range(40):
                never_crashes(lambda: elsewhere(lambda: insert(store, -1)))
                never_crashes(lambda: elsewhere(lambda: len(store)))
        finally:
            stop.set()
            thread.join()
        goes_on(store, list(range(len(done))))
        """,
}


@pytest.mark.parametrize("name", DISK_PROGRAMS)
def test_a_store_on_disk_belongs_to_the_process_that_opened_it(name, tmp_path):
    program = f"{COMMON}\n{DISK}\n{textwrap.dedent(DISK_PROGRAMS[name])}"
    _run(program, str(tmp_path / "database"))


@pytest.mark.parametrize("where", ["child", "parent"])
def test_a_program_that_hangs_says_where(where):
    program = """
        def hangs():
            signal.alarm(0)
            time.sleep(100)
        child("first", lambda: None)
        if "WHERE" == "child":
            child("second", hangs)
        tell("second", "forking")
        hangs()
    """
    with pytest.raises(AssertionError) as failure:
        _run(f"{COMMON}\n{textwrap.dedent(program).replace('WHERE', where)}", limit=8, slow=2)
    said = str(failure.value)
    assert "no end after 8 seconds" in said
    assert "1 child had ended" in said
    assert re.search(r"child second: (pid \d+, forked in|forking)", said)
    assert "in hangs" in said
