"""A native query works at every moment while RDFLib's SPARQL engine is being loaded."""

import subprocess
import sys

import pytest

SETUP = """
import os, signal, sys, threading
from rdflib_turbo import Graph

def check():
    graph = Graph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")
    text = "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> SELECT (xsd:string(?o) AS ?v) { ?s ?p ?o }"
    [[value]] = graph.query(text)
    assert str(value) == "1"

class Meanwhile:
    # While a module of the engine asks for the module with this name.
    @staticmethod
    def find_spec(name, path=None, target=None):
        if name == sys.argv[1]:
            sys.meta_path.remove(Meanwhile)
            meanwhile()

def load():
    import rdflib.plugins.sparql

check()
sys.meta_path.insert(0, Meanwhile)
"""
IN_ANOTHER_THREAD = """
started, asked = threading.Event(), threading.Event()
def meanwhile():
    started.set()
    asked.wait(30)

thread = threading.Thread(target=load)
thread.start()
assert started.wait(30)
check()
asked.set()
thread.join()
check()
"""
IN_THE_SAME_THREAD = """
meanwhile = check
load()
check()
"""
IN_A_CHILD = """
started, asked = threading.Event(), threading.Event()
def meanwhile():
    started.set()
    asked.wait(30)

thread = threading.Thread(target=load)
thread.start()
assert started.wait(30)
child = os.fork()
if not child:
    signal.alarm(20)
    check()
    os._exit(0)
asked.set()
thread.join()
status = os.waitpid(child, 0)[1]
assert status == 0, f"The child ended with {status}"
"""
AFTER_A_FAILURE = """
def meanwhile():
    check()
    raise ImportError("not this time")

try:
    load()
except ImportError as error:
    assert str(error) == "not this time"
else:
    raise AssertionError("It was loaded")
check()
load()
check()
"""


@pytest.mark.parametrize(
    # The module of the functions asks for the first one before it has its table, and the
    # package asks for the second one when that module is complete.
    "module",
    ["pyparsing", "rdflib.plugins.sparql.processor"],
)
@pytest.mark.parametrize(
    "program",
    [
        pytest.param(IN_ANOTHER_THREAD, id="another-thread"),
        pytest.param(IN_THE_SAME_THREAD, id="same-thread"),
        pytest.param(
            IN_A_CHILD,
            id="forked-child",
            marks=pytest.mark.skipif(sys.platform == "win32", reason="Windows has no fork"),
        ),
        pytest.param(AFTER_A_FAILURE, id="failed-import"),
    ],
)
def test_a_query_while_the_engine_is_being_loaded(program, module):
    command = [sys.executable, "-W", "ignore", "-c", SETUP + program, module]
    done = subprocess.run(command, capture_output=True, text=True, timeout=100, check=False)
    assert done.returncode == 0, done.stderr
