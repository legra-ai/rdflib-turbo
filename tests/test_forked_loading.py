"""A forked child can use what a thread of its parent was loading for the first time."""

import os
import subprocess
import sys
import threading
from importlib.util import module_from_spec, spec_from_file_location
from types import ModuleType, SimpleNamespace

import pytest
from rdflib import plugin
from rdflib.parser import Parser
from rdflib_turbo import _loading

NEEDS_FORK = pytest.mark.skipif(not hasattr(os, "fork"), reason="This system has no fork")

PROGRAM = """
import importlib.util, io, os, pickle, signal, sys, threading, warnings
import rdflib, rdflib_turbo
from rdflib_turbo import _loading

ONE = "<urn:a> <urn:p> 1 ."

def use():
    store = rdflib_turbo.Store()
    if os.environ["RDFLIB_TURBO_ALIAS"] == "1":
        # A graph of rdflib-turbo too. RDFLib's own loads its plugins without telling anybody.
        rdflib.Graph().parse(data=ONE, format="turtle")
    graph = rdflib_turbo.Graph().parse(data=ONE, format="turtle")
    formulas = rdflib_turbo.Graph().parse(data="{<urn:a> <urn:b> 2} <urn:c> 3 .", format="n3")
    assert len(list(formulas.query("SELECT * { ?s ?p ?o }"))) == 1
    formulas.update("INSERT DATA { <urn:a> <urn:b> 4 }")
    assert len(formulas) == 2
    result = graph.query("SELECT * { ?s ?p ?o }")
    for name in ("xml", "json", "csv"):
        text = result.serialize(format=name)
        assert len(rdflib_turbo.Result.parse(io.BytesIO(text), format=name)) == 1
    rdflib_turbo.Graph().parse(data={"@id": "urn:a", "urn:p": 1}, format="json-ld")
    assert len(pickle.loads(pickle.dumps(graph))) == 1
    trix = rdflib_turbo.Dataset().serialize(format="trix")
    rdflib_turbo.Dataset().parse(data=trix, format="trix")

def in_a_child(work):
    child = os.fork()
    if child:
        return os.waitpid(child, 0)[1]
    signal.alarm(20)
    work()
    os._exit(0)
"""
SLOWLY = """
reached = threading.Event()
class Slowly:
    @staticmethod
    def find_spec(name, path=None, target=None):
        if name != sys.argv[1]:
            return None
        sys.meta_path.remove(Slowly)
        spec = importlib.util.find_spec(name)
        execute = spec.loader.exec_module
        def slowly(module):
            reached.set()
            threading.Event().wait(0.5)
            execute(module)
        spec.loader.exec_module = slowly
        return spec

sys.meta_path.insert(0, Slowly)
errors = []
def first():
    try:
        use()
    except BaseException as error:
        errors.append(error)

thread = threading.Thread(target=first, daemon=True)
thread.start()
assert reached.wait(20), errors
"""
LATE = [
    "rdflib_turbo.store",
    "rdflib_turbo.graph",
    "rdflib_turbo._formula_sparql",
    "rdflib_turbo._jsonld_parser",
    "rdflib_turbo._result_formats",
    "rdflib.plugins.sparql",
    "rdflib.plugins.parsers.trix",
]


def run(program, *arguments, aliases):
    names = "RDFLIB_TURBO_ALIAS", "TURBO_ALIAS"
    ran = subprocess.run(
        [sys.executable, "-W", "ignore", "-c", PROGRAM + program, *arguments],
        env={**os.environ, **dict.fromkeys(names, str(int(aliases)))},
        capture_output=True,
        text=True,
        timeout=100,
        check=False,
    )
    assert ran.returncode == 0, ran.stderr
    return ran.stdout


@NEEDS_FORK
@pytest.mark.parametrize("aliases", [False, True], ids=["without-aliases", "with-aliases"])
@pytest.mark.parametrize("module", LATE)
def test_a_child_has_what_a_thread_of_its_parent_was_loading(module, aliases):
    check = "status = in_a_child(use)\nthread.join()\nassert (status, errors) == (0, []), errors\n"
    run(SLOWLY + check, module, aliases=aliases)


@pytest.mark.parametrize("aliases", [False, True], ids=["without-aliases", "with-aliases"])
def test_everything_is_loaded_while_a_fork_waits(aliases):
    program = """
class Reports:
    @staticmethod
    def find_spec(name, path=None, target=None):
        frame = sys._getframe(1)
        while frame and frame.f_globals.get("__name__", "").partition(".")[0] != "rdflib_turbo":
            frame = frame.f_back
        if frame and not _loading.LOADING._is_owned():
            print(name, "from", frame.f_globals["__name__"], frame.f_code.co_name)

sys.meta_path.insert(0, Reports)
use()
"""
    assert run(program, aliases=aliases) == ""


@NEEDS_FORK
def test_neither_a_fork_nor_a_thread_waits_for_ever():
    program = """
_loading.LONGEST_WAIT = 0.1
taken, done = threading.Event(), threading.Event()
def keep():
    # What a plugin can do while RDFLib loads it.
    with _loading.loading():
        taken.set()
        done.wait()

thread = threading.Thread(target=keep, daemon=True)
thread.start()
taken.wait()
rdflib_turbo.Store()
with warnings.catch_warnings(record=True) as given:
    warnings.simplefilter("always")
    assert in_a_child(use) == 0
assert "this fork waits no longer" in str(given[0].message), given
done.set()
thread.join()
use()
assert in_a_child(use) == 0
"""
    run(program, aliases=False)


@NEEDS_FORK
def test_a_module_can_fork_while_it_is_loaded():
    program = """
with _loading.loading():
    child = os.fork()
    if not child:
        signal.alarm(20)
    use()
assert not _loading.LOADING._is_owned()
thread = threading.Thread(target=use)
thread.start()
thread.join()
if not child:
    os._exit(0)
assert os.waitpid(child, 0)[1] == 0
"""
    run(program, aliases=False)


@pytest.fixture
def lock(monkeypatch):
    """A lock of our own, so that a test can take it as a thread of the parent does."""
    lock = threading.RLock()
    monkeypatch.setattr(_loading, "LOADING", lock)
    monkeypatch.setattr(_loading, "LONGEST_WAIT", 0.01)
    return lock


def in_another_thread(work):
    thread = threading.Thread(target=work)
    thread.start()
    thread.join()


def test_an_unfinished_module_is_asked_for_again(monkeypatch):
    module = ModuleType("a_module_of_a_test")
    module.__spec__ = SimpleNamespace(_initializing=True)
    monkeypatch.setitem(sys.modules, module.__name__, module)
    monkeypatch.setattr(_loading, "_loaded", set())
    assert _loading.load(module.__name__) is module
    assert not _loading._loaded
    module.__spec__._initializing = False
    assert _loading.load(module.__name__) is module
    assert _loading._loaded == {module.__name__}


def test_a_plugin_comes_with_the_reader_of_xml(monkeypatch):
    found = plugin.get("trix", Parser)
    monkeypatch.setattr(plugin._plugins["trix", Parser], "_class", None)
    monkeypatch.setattr(_loading, "_loaded", set())
    assert _loading.plugin_class("trix", Parser) is found
    assert "xml.sax.expatreader" in _loading._loaded
    assert _loading.plugin_class("trix", Parser) is found


def test_the_wait_ends_without_the_lock(lock):
    in_another_thread(lock.acquire)
    with _loading.loading():
        assert not lock._is_owned()
    with pytest.warns(RuntimeWarning, match="this fork waits no longer"):
        _loading._before_fork()
    _loading._in_the_parent()
    assert not lock._is_owned()


def test_a_fork_gives_the_lock_back_in_the_parent(lock):
    with _loading.loading():
        _loading._before_fork()
        _loading._in_the_parent()
        assert lock._is_owned()
    assert not lock._is_owned()


def loaded_again(name):
    """A second copy of a module, with values of its own."""
    path = os.path.join(os.path.dirname(_loading.__file__), f"{name}.py")
    spec = spec_from_file_location(f"rdflib_turbo.{name}", path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize("name", ["_loading", "_namespaces"])
def test_a_system_without_fork(name, monkeypatch):
    monkeypatch.delattr(os, "register_at_fork", raising=False)
    loaded_again(name)


@pytest.fixture
def handlers(monkeypatch):
    """What a module registers for a fork, also on Windows, which has none."""
    handlers = {}
    monkeypatch.setattr(
        os, "register_at_fork", lambda **given: handlers.update(given), raising=False
    )
    return handlers


@pytest.mark.parametrize("own", [False, True])
def test_a_fork_gives_the_lock_back_in_the_child(own, handlers):
    module, done = loaded_again("_loading"), []
    # A lock of Windows cannot be renewed.
    module.LOADING = SimpleNamespace(
        _is_owned=lambda: own,
        release=lambda: done.append("given back"),
        _at_fork_reinit=lambda: done.append("renewed"),
    )
    handlers["after_in_child"]()
    assert done == ["given back" if own else "renewed"]


def test_a_child_counts_its_fork(handlers):
    module = loaded_again("_namespaces")
    before = module._renewing
    handlers["after_in_child"]()
    assert (module._forks, module._forked_by) == (1, threading.get_ident())
    assert module._renewing is not before
