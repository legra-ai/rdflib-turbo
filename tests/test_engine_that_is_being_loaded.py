"""A native query works at every moment while RDFLib's SPARQL engine is being loaded."""

import os
import subprocess
import sys
from importlib.util import module_from_spec, spec_from_file_location
from types import ModuleType, SimpleNamespace

import pytest
from rdflib_turbo import Graph, _functions

NO_FORK = pytest.mark.skipif(sys.platform == "win32", reason="Windows has no fork")

SETUP = """
import importlib.util, os, signal, sys, threading
from rdflib_turbo import Graph

def check():
    graph = Graph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")
    text = "PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> SELECT (xsd:string(?o) AS ?v) { ?s ?p ?o }"
    [[value]] = graph.query(text)
    assert str(value) == "1"

class Meanwhile:
    # Runs meanwhile() before the first line of the module with this name. Not when Python looks
    # for the module: it has a lock then that a fork waits for.
    @staticmethod
    def find_spec(name, path=None, target=None):
        if name != sys.argv[1]:
            return None
        sys.meta_path.remove(Meanwhile)
        spec = importlib.util.find_spec(name)
        execute = spec.loader.exec_module
        def both(module):
            meanwhile()
            execute(module)
        spec.loader.exec_module = both
        return spec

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
            marks=NO_FORK,
        ),
        pytest.param(AFTER_A_FAILURE, id="failed-import"),
    ],
)
def test_a_query_while_the_engine_is_being_loaded(program, module):
    command = [sys.executable, "-W", "ignore", "-c", SETUP + program, module]
    done = subprocess.run(command, capture_output=True, text=True, timeout=100, check=False)
    assert done.returncode == 0, done.stderr


PLUGIN = """
from rdflib import Literal, Variable

def evaluate(context, part):
    if part.name != "BGP":
        raise NotImplementedError
    answer = context.push()
    answer[Variable("o")] = Literal(42)
    return iter([answer.solution()])
"""
WITH_THE_PLUGIN = """
import importlib.util, os, signal, sys, threading
from rdflib_turbo import Graph

graph = Graph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")

def ask():
    [[value]] = graph.query("SELECT ?o { ?s ?p ?o }")
    return value.toPython()

def refused():
    try:
        value = ask()
    except RuntimeError as error:
        assert "rdf.plugins.sparqleval" in str(error), error
    else:
        raise AssertionError(value)

class Meanwhile:
    # Runs meanwhile() before the first line of the module with this name. Not when Python looks
    # for the module: it has a lock then that a fork waits for.
    @staticmethod
    def find_spec(name, path=None, target=None):
        if name != sys.argv[1]:
            return None
        sys.meta_path.remove(Meanwhile)
        spec = importlib.util.find_spec(name)
        execute = spec.loader.exec_module
        def both(module):
            meanwhile()
            execute(module)
        spec.loader.exec_module = both
        return spec

started, release = threading.Event(), threading.Event()
def hold():
    started.set()
    release.wait(30)

def load():
    importlib.import_module("rdflib.plugins.sparql")
"""
WAITS = """
meanwhile = hold
sys.meta_path.insert(0, Meanwhile)
loader = threading.Thread(target=load)
loader.start()
assert started.wait(30)
answers = []
asking = threading.Thread(target=lambda: answers.append(ask()))
asking.start()
asking.join(0.5)
assert asking.is_alive() and not answers, answers
release.set()
asking.join(30)
loader.join(30)
assert answers == [42] and ask() == 42, answers
"""
THE_LOADER_GOES_ON = """
before = []
def meanwhile():
    before.append(ask())  # The plugin is not there yet.

sys.meta_path.insert(0, Meanwhile)
assert ask() == 42
assert before == [1], before
"""
REFUSES_IN_A_CHILD = """
meanwhile = hold
sys.meta_path.insert(0, Meanwhile)
loader = threading.Thread(target=load)
loader.start()
assert started.wait(30)
child = os.fork()
if not child:
    signal.alarm(20)
    refused()
    os._exit(0)
release.set()
loader.join(30)
status = os.waitpid(child, 0)[1]
assert status == 0, f"The child ended with {status}"
assert ask() == 42
if not (child := os.fork()):
    os._exit(ask() != 42)
assert os.waitpid(child, 0)[1] == 0
"""
CHILD_OF_THE_LOADER = """
child = None
def meanwhile():
    global child
    child = os.fork()

sys.meta_path.insert(0, Meanwhile)
assert ask() == 42
if not child:
    os._exit(0)
assert os.waitpid(child, 0)[1] == 0
"""


@pytest.mark.parametrize("module", ["pyparsing", "rdflib.plugins.sparql.processor", "the_plugin"])
@pytest.mark.parametrize(
    "program",
    [
        pytest.param(WAITS, id="waits-for-another-thread"),
        pytest.param(THE_LOADER_GOES_ON, id="the-loader-goes-on"),
        pytest.param(REFUSES_IN_A_CHILD, id="refuses-in-a-child", marks=NO_FORK),
        pytest.param(CHILD_OF_THE_LOADER, id="child-of-the-loader", marks=NO_FORK),
    ],
)
def test_a_query_never_misses_an_installed_plugin(program, module, tmp_path):
    install(tmp_path, the_plugin=PLUGIN)
    run_with(tmp_path, WITH_THE_PLUGIN + program, module)


ASKS = """
import sys
from the_graph import ask
answers = [ask()]
"""
IN_A_THREAD = """
import sys, threading
from the_graph import ask
answers = []
def work():
    try:
        answers.append(ask())
    except RuntimeError as error:
        answers.append(str(error))

thread = threading.Thread(target=work)
thread.start()
thread.join()
"""
THE_GRAPH = """
import sys
import rdflib, rdflib_turbo

kind = rdflib.graph.Graph if sys.argv[1] == "rdflib" else rdflib_turbo.Graph
graph = kind().parse(data="<urn:a> <urn:p> 1 .", format="turtle")

def ask():
    [[value]] = graph.query("SELECT ?o { ?s ?p ?o }")
    return value.toPython()
"""
ALL_ANSWERS = """
import the_graph
from rdflib_turbo import _functions
_functions._LONGEST_WAIT = 0.5
after = the_graph.ask()
print([*(sys.modules[name].answers for name in sys.argv[2:]), after, the_graph.ask()])
"""


@pytest.mark.parametrize("asks", [("first",), ("second",), ("first", "second")])
def test_a_plugin_that_asks_while_it_is_loaded_gets_the_answer_of_rdflib(asks, tmp_path):
    plugins = {name: (ASKS if name in asks else "") + PLUGIN for name in ("first", "second")}
    if asks == ("first",):
        del plugins["second"]
    install(tmp_path, **plugins)
    (tmp_path / "the_graph.py").write_text(THE_GRAPH)
    ours, original = (
        run_with(tmp_path, "import sys\n" + ALL_ANSWERS, graph, *asks)
        for graph in ("ours", "rdflib")
    )
    assert ours == original
    assert ours.endswith(", 42, 42]\n")
    # One of two plugins finds the other one there already.
    assert len(asks) == 1 or "[1], [42]" in ours or "[42], [1]" in ours


def test_a_plugin_that_waits_for_a_query_in_a_thread_does_not_wait_for_ever(tmp_path):
    install(tmp_path, first=IN_A_THREAD + PLUGIN)
    (tmp_path / "the_graph.py").write_text(THE_GRAPH)
    answer = run_with(tmp_path, "import sys\n" + ALL_ANSWERS, "ours", "first")
    assert "within 0.5 seconds" in answer and answer.endswith(", 42, 42]\n")


NEEDS_A_LOCK_OF_THE_PROGRAM = """
import the_graph
with the_graph.lock:
    pass
"""
ASKS_WITH_THAT_LOCK = """
import importlib, sys, threading
import the_graph
from rdflib_turbo import _functions

_functions._LONGEST_WAIT = 0.5
the_graph.lock = threading.Lock()
loader = threading.Thread(target=importlib.import_module, args=["rdflib.plugins.sparql"])
with the_graph.lock:
    loader.start()
    while "first" not in sys.modules:
        pass
    try:
        print(the_graph.ask())
    except RuntimeError as error:
        print(error)
loader.join(30)
print(the_graph.ask())
"""


def test_a_query_with_a_lock_that_a_plugin_needs_does_not_wait_for_ever(tmp_path):
    install(tmp_path, first=NEEDS_A_LOCK_OF_THE_PROGRAM + PLUGIN)
    (tmp_path / "the_graph.py").write_text(THE_GRAPH)
    error, after = run_with(tmp_path, ASKS_WITH_THAT_LOCK, "ours").splitlines()
    assert "within 0.5 seconds" in error and after == "42"


def install(folder, **plugins):
    """Packages that each have a module with this source and register its plugin."""
    for name, source in plugins.items():
        (folder / f"{name}.py").write_text(source)
        metadata = folder / f"{name}-1.0.dist-info"
        metadata.mkdir()
        (metadata / "METADATA").write_text(
            f"Metadata-Version: 2.1\nName: {name.replace('_', '-')}\nVersion: 1.0\n"
        )
        (metadata / "entry_points.txt").write_text(
            f"[rdf.plugins.sparqleval]\n{name} = {name}:evaluate\n"
        )


def run_with(folder, program, *arguments):
    path = os.pathsep.join(filter(None, [str(folder), os.environ.get("PYTHONPATH")]))
    done = subprocess.run(
        [sys.executable, "-W", "ignore", "-c", program, *arguments],
        capture_output=True,
        text=True,
        timeout=100,
        check=False,
        env={**os.environ, "PYTHONPATH": path},
    )
    assert done.returncode == 0, done.stderr
    return done.stdout


def test_a_module_that_the_program_made_itself(monkeypatch):
    names = "rdflib.plugins.sparql", "rdflib.plugins.sparql.operators"
    for name in names:
        monkeypatch.setitem(
            sys.modules, name, SimpleNamespace(CUSTOM_EVALS={}, _CUSTOM_FUNCTIONS={})
        )
    graph = Graph().parse(data="<urn:a> <urn:p> 1 .", format="turtle")
    assert graph.query("ASK { ?s ?p 1 }").askAnswer


@pytest.fixture
def unfinished(monkeypatch):
    """An engine that Python is still loading, in a program that has a plugin for it."""
    engine = ModuleType("rdflib.plugins.sparql")
    engine.CUSTOM_EVALS = {}
    engine.__spec__ = SimpleNamespace(_initializing=True)
    monkeypatch.setitem(sys.modules, engine.__name__, engine)
    monkeypatch.setattr(_functions, "_has_evaluation_plugins", lambda: True)
    monkeypatch.setattr(_functions, "_left_behind", None)
    return engine


def test_a_query_goes_on_when_another_thread_has_loaded_the_engine(unfinished, monkeypatch):
    slept = []

    def sleep(seconds):
        slept.append(seconds)
        if len(slept) == 2:
            unfinished.CUSTOM_EVALS["a plugin"] = print
            unfinished.__spec__._initializing = False

    clock = SimpleNamespace(sleep=sleep, monotonic=lambda: 0)
    monkeypatch.setattr(_functions, "time", clock)
    assert _functions._custom_evals() == {"a plugin": print}
    assert len(slept) == 2


def test_a_query_waits_no_longer_than_the_limit(unfinished, monkeypatch):
    monkeypatch.setattr(_functions, "_LONGEST_WAIT", 0.01)
    with pytest.raises(RuntimeError, match=r"within 0\.01 seconds"):
        _functions._custom_evals()


def test_the_thread_that_loads_the_engine_gets_it_as_it_is(unfinished):
    unfinished.CUSTOM_EVALS["an earlier plugin"] = print
    unfinished.ask = _functions._custom_evals
    exec("answer = ask()", vars(unfinished))
    assert unfinished.answer == {"an earlier plugin": print}


def test_a_child_does_not_wait_for_an_engine_that_was_left_behind(unfinished):
    _functions._after_fork()
    with pytest.raises(RuntimeError, match="before the fork"):
        _functions._custom_evals()
    unfinished.__spec__._initializing = False
    _functions._after_fork()
    assert _functions._left_behind is None


def loaded_again(name):
    """A second copy of a module, with values of its own."""
    path = os.path.join(os.path.dirname(_functions.__file__), f"{name}.py")
    spec = spec_from_file_location(f"rdflib_turbo.{name}", path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize("name", ["_functions", "_sparql_text"])
def test_a_system_without_fork(name, monkeypatch):
    monkeypatch.delattr(os, "register_at_fork", raising=False)
    loaded_again(name)


# The next two run on Windows too, which has no fork and no locks that can be renewed.
def test_a_child_learns_that_the_engine_was_left_behind(unfinished, monkeypatch):
    handlers = []
    monkeypatch.setattr(
        os, "register_at_fork", lambda **given: handlers.append(given), raising=False
    )
    module = loaded_again("_functions")
    [[(moment, handler)]] = [given.items() for given in handlers]
    assert moment == "after_in_child"
    handler()
    assert module._left_behind is unfinished


@pytest.mark.parametrize("own", [False, True])
def test_a_child_renews_the_lock_of_the_parser_unless_it_has_it(own, monkeypatch):
    handlers, renewed = [], []
    monkeypatch.setattr(
        os, "register_at_fork", lambda **given: handlers.append(given), raising=False
    )
    module = loaded_again("_sparql_text")
    lock = SimpleNamespace(_is_owned=lambda: own, _at_fork_reinit=lambda: renewed.append(True))
    module.READING_SPARQL = lock
    # pyparsing has locks of its own.
    module.ParserElement = SimpleNamespace(packrat_cache_lock=lock, recursion_lock=lock)
    [[(moment, handler)]] = [given.items() for given in handlers]
    assert moment == "after_in_child"
    handler()
    assert renewed == ([] if own else [True] * 3)
