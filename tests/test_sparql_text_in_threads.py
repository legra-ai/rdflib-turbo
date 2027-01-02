"""RDFLib's parser of SPARQL text is used by one thread at a time, also in a forked process."""

import os
import signal
import subprocess
import sys
import threading
import time

import pytest
from pyparsing import ParserElement
from rdflib_turbo import Graph, _sparql_text

FIRST_USES = """
import sys, threading
from rdflib_turbo import Graph

sys.setswitchinterval(1e-6)
graph = Graph().parse(data="<urn:a> <urn:b> 1 . {<urn:a> <urn:b> 2} <urn:c> <urn:d> .", format="n3")
together, wrong = threading.Barrier(8), []

def work(number):
    together.wait()
    try:
        rows = list(graph.query(
            "PREFIX : <urn:> SELECT ?o (?o + 1 AS ?n) { :a :b ?o FILTER(?o > 0 && ?o != 3) } ORDER BY ?o"
        ))
        assert [int(row.n) for row in rows] == [2], rows
        graph.update(f"PREFIX : <urn:> INSERT {{ :x{number} :y ?o }} WHERE {{ :a :b ?o }}")
    except BaseException as error:
        wrong.append(repr(error))

threads = [threading.Thread(target=work, args=(number,)) for number in range(8)]
for thread in threads:
    thread.start()
for thread in threads:
    thread.join()
assert not wrong, wrong[0]
assert len(graph) == 10
"""


@pytest.mark.parametrize("attempt", range(8))
def test_threads_that_start_together_all_get_their_answer(attempt):
    run(FIRST_USES)


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
@pytest.mark.parametrize(
    "lock",
    [
        _sparql_text.READING_SPARQL,
        ParserElement.packrat_cache_lock,
        ParserElement.recursion_lock,
    ],
    ids=["ours", "cache-of-pyparsing", "recursion-of-pyparsing"],
)
def test_a_child_never_waits_for_a_thread_that_was_reading(lock):
    taken, go_on = threading.Event(), threading.Event()

    def hold():
        with lock:
            taken.set()
            go_on.wait(60)

    thread = threading.Thread(target=hold, daemon=True)
    thread.start()
    assert taken.wait(30)
    graph = Graph().parse(data="<urn:a> <urn:b> 1 . {<urn:a> <urn:b> 2} <urn:c> 3 .", format="n3")
    try:
        assert ends_well(lambda: len(list(graph.query("SELECT * { <urn:a> ?p ?o }"))) == 1)
    finally:
        go_on.set()
        thread.join(30)


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
def test_a_thread_that_forks_with_the_lock_keeps_it_and_gives_it_back():
    lock = _sparql_text.READING_SPARQL
    with lock:
        assert ends_well(lambda: lock._is_owned() and not lock.release() and not lock._is_owned())
        assert lock._is_owned()


# RDFLib's parser itself makes the literals of numbers, here with a function of the program. Those
# of other datatypes come after it.
WITH_A_DATATYPE = """
import os, signal, sys, threading
from rdflib import XSD
from rdflib.term import bind
from rdflib_turbo import Graph, _sparql_text

_sparql_text.LONGEST_WAIT = 0.5
graph = Graph().parse(data="<urn:a> <urn:b> 1 . {<urn:a> <urn:b> 2} <urn:c> 3 .", format="n3")
TEXT = "SELECT ?o { <urn:a> <urn:b> ?o FILTER(?o != 5e0) }"
calls, errors = [], []

def ask(text="SELECT ?o { <urn:a> <urn:b> ?o }"):
    [[value]] = graph.query(text)
    return value.toPython()

def value(text):
    if text == "5e0":
        calls.append(text)
        if len(calls) == 1:
            try:
                assert _sparql_text.READING_SPARQL._is_owned()
                first()
            except BaseException as error:  # RDFLib only logs it.
                errors.append(error)
    return float(text)

bind(XSD.double, float, value)

def in_a_thread():
    answers = []
    thread = threading.Thread(target=lambda: answers.append(ask()))
    thread.start()
    thread.join(30)
    assert answers == [1], answers
"""
QUERIES_WHILE_READING = """
def first():
    assert ask() == 1
"""
WAITS_WHILE_READING = """
first = in_a_thread
"""
FORKS_WHILE_READING = """
child = None
def first():
    global child
    child = os.fork()
    if not child:
        signal.alarm(20)
"""
AFTERWARDS = """
ask(TEXT)
assert calls and not errors, errors
in_a_thread()
assert not _sparql_text.READING_SPARQL._is_owned()
if "child" in globals():
    if not child:
        os._exit(0)
    assert os.waitpid(child, 0)[1] == 0
"""


@pytest.mark.parametrize(
    "program",
    [
        pytest.param(QUERIES_WHILE_READING, id="queries"),
        pytest.param(WAITS_WHILE_READING, id="waits-for-a-thread-that-queries"),
        pytest.param(
            FORKS_WHILE_READING,
            id="forks",
            marks=pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork"),
        ),
    ],
)
def test_a_function_that_the_parser_calls_can(program):
    run(WITH_A_DATATYPE + program + AFTERWARDS)


BROKEN_FIRST = """
import threading
from rdflib_turbo import Graph

graph = Graph().parse(data="<urn:a> <urn:b> 1 . {<urn:a> <urn:b> 2} <urn:c> 3 .", format="n3")
BROKEN = [
    "SELECT", "SELECT ?o { ?s ?p ?o", "SELECT ?o { ?s ?p ?o FILTER(?o > ) }", "PREFIX : <urn:",
    "SELECT ?o { ?s ?p 'x'^^ }", "ASK { ?s <urn:b>/ ?o }", "CONSTRUCT { ?s ?p } { ?s ?p ?o }",
    "SELECT (COUNT(?o) AS ) { ?s ?p ?o }",
]
together, wrong = threading.Barrier(len(BROKEN)), []

def work(broken):
    together.wait()
    try:
        list(graph.query(broken))
    except Exception as error:
        if type(error).__name__ != "ParseException":
            wrong.append(repr(error))
    else:
        wrong.append(broken)

threads = [threading.Thread(target=work, args=(broken,)) for broken in BROKEN]
for thread in threads:
    thread.start()
for thread in threads:
    thread.join()
assert not wrong, wrong
for text in (
    "SELECT ?o { ?s <urn:b> ?o FILTER(?o > 0 && ?o = 1.0e0) }",
    "PREFIX : <urn:> SELECT (SUM(?o) AS ?n) { ?s :b ?o } GROUP BY ?s HAVING(COUNT(?o) = 1)",
    "SELECT ?o { ?s <urn:b>|^<urn:z>+ ?o OPTIONAL { ?s ?q 'x'@en } FILTER(isLiteral(?o)) }",
):
    assert [int(row[0]) for row in graph.query(text)] == [1], text
"""


def test_broken_queries_leave_nothing_behind_for_the_next_ones():
    run(BROKEN_FIRST)


def run(program):
    ran = subprocess.run(
        [sys.executable, "-W", "ignore", "-c", program],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert ran.returncode == 0, ran.stderr


def test_a_query_is_read_without_the_lock_after_the_limit(monkeypatch):
    monkeypatch.setattr(_sparql_text, "LONGEST_WAIT", 0.01)
    taken, go_on = threading.Event(), threading.Event()

    def hold():
        with _sparql_text.READING_SPARQL:
            taken.set()
            go_on.wait(60)

    thread = threading.Thread(target=hold, daemon=True)
    thread.start()
    assert taken.wait(30)
    try:
        assert _sparql_text.parse_query("ASK { ?s ?p ?o }")
        assert not _sparql_text.READING_SPARQL._is_owned()
    finally:
        go_on.set()
        thread.join(30)


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
def test_a_child_frees_the_lock_unless_its_own_thread_has_it(monkeypatch):
    lock = threading.RLock()
    monkeypatch.setattr(_sparql_text, "READING_SPARQL", lock)
    with lock:
        _sparql_text._in_the_child()
        assert lock._is_owned()
    other = threading.Thread(target=lock.acquire)
    other.start()
    other.join()
    assert not lock.acquire(blocking=False)
    _sparql_text._in_the_child()
    assert lock.acquire(blocking=False)


def ends_well(check):
    process = os.fork()
    if not process:
        code = 1
        try:
            code = not check()
        finally:
            os._exit(code)
    end = time.monotonic() + 30
    while time.monotonic() < end:
        ended, status = os.waitpid(process, os.WNOHANG)
        if ended:
            return status == 0
        time.sleep(0.005)
    os.kill(process, signal.SIGKILL)
    os.waitpid(process, 0)
    raise AssertionError("The child hangs")
