"""What works in a process that was forked after, or during, native work.

Each program runs in a process of its own with a time limit, and so does each child in it: without
the fixes a child ended with signal 5 on macOS, or waited forever.
"""

import os
import subprocess
import sys
import textwrap

import pytest

pytestmark = pytest.mark.skipif(not hasattr(os, "fork"), reason="Only where a process can fork")

COMMON = """
import gc, os, signal, sys, threading, time

from rdflib import Literal, URIRef
from rdflib.plugins.sparql.operators import register_custom_function
from rdflib_turbo import Graph, Store

u = URIRef("urn:x:a")
DATA = "<urn:a> <urn:b> 1 ."
INSERT = "INSERT DATA { <urn:a> <urn:b> 1 }"
CALL = "INSERT { ?s <urn:n> ?n } WHERE { ?s ?p ?o BIND(<urn:f:f>(?o) AS ?n) }"

def child(name, action):
    "Run the action in a forked child, which must end by itself and without an error."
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
    status = os.waitpid(process, 0)[1]
    assert status == 0, (name, status)

def never_crashes(action):
    "A lock that another thread holds during the fork stays locked: the child may wait for it."
    process = os.fork()
    if not process:
        signal.alarm(3)
        action()
        os._exit(0)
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


@pytest.mark.parametrize("name", PROGRAMS)
def test_a_forked_child_works_or_gets_an_error(name):
    source = f"{COMMON}\nCOMMON = {COMMON!r}\n{textwrap.dedent(PROGRAMS[name])}"
    ran = subprocess.run(
        [sys.executable, "-W", "ignore", "-c", source],
        capture_output=True,
        text=True,
        timeout=150,
    )
    assert ran.returncode == 0, ran.stderr
