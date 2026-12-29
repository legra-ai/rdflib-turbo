"""``import rdflib`` serves rdflib-turbo's graphs, and the switches turn it off (ADR 0081)."""

import importlib
import importlib.machinery
import os
import runpy
import subprocess
import sys
from pathlib import Path

import pytest
import rdflib
import rdflib.graph
import rdflib_turbo
import rdflib_turbo_alias as hook
from rdflib.plugins.stores.memory import Memory
from rdflib_turbo import _alias as overlay
from rdflib_turbo.store import Store
from rdflib_turbo_alias import RDFLIB, AliasFinder, OverlayLoader, TurboAlias, TurboAliasError

ROOT = Path(__file__).resolve().parents[1]
PTH = (ROOT / "python/rdflib_turbo_alias.pth").read_text()
SWITCHES = ("RDFLIB_TURBO_ALIAS", "OWLRL_TURBO_ALIAS", "PYSHACL_TURBO_ALIAS", "TURBO_ALIAS")


def alias_env(**values):
    env = {k: v for k, v in os.environ.items() if k not in SWITCHES}
    env.update(values)
    return env


def python(code, env):
    # A source checkout has no site-packages .pth; run its exact line first.
    completed = subprocess.run(
        [sys.executable, "-c", PTH + code],
        capture_output=True,
        text=True,
        env=env,
        timeout=120,
        check=False,
    )
    return completed.returncode, completed.stdout.strip(), completed.stderr


def test_the_pth_line_installs_the_alias():
    assert PTH == "import rdflib_turbo_alias; rdflib_turbo_alias.install()\n"


def test_the_hook_module_defines_its_alias_without_engine_imports():
    namespace = runpy.run_path(hook.__file__, run_name="rdflib_turbo_alias_fresh")
    assert namespace["RDFLIB"].switch == "RDFLIB_TURBO_ALIAS"
    assert namespace["SHARED_SWITCH"] == "TURBO_ALIAS"
    assert namespace["TYPE_CHECKING"] is False


@pytest.mark.parametrize(
    "environ",
    [
        {"RDFLIB_TURBO_ALIAS": "0"},
        {"RDFLIB_TURBO_ALIAS": " Off "},
        {"RDFLIB_TURBO_ALIAS": "FALSE"},
        {"TURBO_ALIAS": "no"},
        {"RDFLIB_TURBO_ALIAS": "1", "TURBO_ALIAS": "0"},
    ],
)
def test_either_switch_turns_the_alias_off(environ):
    assert not RDFLIB.enabled(environ)
    assert AliasFinder(RDFLIB, environ).find_spec("rdflib") is None


@pytest.mark.parametrize("environ", [{}, {"RDFLIB_TURBO_ALIAS": "1"}, {"TURBO_ALIAS": "yes"}])
def test_the_alias_is_on_by_default(environ):
    assert RDFLIB.enabled(environ)


def test_the_finder_serves_only_the_top_level_package_from_the_real_rdflib():
    finder = AliasFinder(RDFLIB, {})
    assert finder.find_spec("rdflib.term") is None
    assert finder.find_spec("rdflib_turbo") is None
    spec = finder.find_spec("rdflib")
    real = importlib.machinery.PathFinder.find_spec("rdflib")
    assert spec.origin == real.origin == rdflib.__file__
    assert spec.submodule_search_locations == real.submodule_search_locations
    assert isinstance(spec.loader, OverlayLoader) and spec.loader.overlay == "rdflib_turbo._alias"
    # Resource readers and source access stay the real loader's.
    assert spec.loader.get_filename("rdflib") == rdflib.__file__


def test_the_overlay_loader_executes_the_real_package_then_the_overlay():
    spec = AliasFinder(RDFLIB, {}).find_spec("rdflib")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    assert module.__turbo__ is True and module.__turbo_version__ == rdflib_turbo.__version__
    assert module.Graph is overlay.Graph and module.Dataset is overlay.Dataset
    assert module.URIRef is rdflib.URIRef and module.__version__ == rdflib.__version__


def test_a_missing_real_rdflib_is_a_typed_error(monkeypatch):
    monkeypatch.setattr(importlib.machinery.PathFinder, "find_spec", lambda *_: None)
    with pytest.raises(TurboAliasError) as error:
        AliasFinder(RDFLIB, {}).find_spec("rdflib")
    message = str(error.value)
    assert error.value.name == "rdflib" and isinstance(error.value, ImportError)
    assert "rdflib-turbo" in message and "real rdflib distribution" in message
    assert "RDFLIB_TURBO_ALIAS=0" in message and "TURBO_ALIAS=0" in message


def test_install_registers_one_finder_first():
    finders = [object()]
    finder = hook.install(finders)
    assert finders[0] is finder and finder.alias is RDFLIB
    assert hook.install(finders) is finder and len(finders) == 2


def test_turbo_alias_keeps_its_fields():
    alias = TurboAlias(name="x", overlay="x_turbo._alias", distribution="x-turbo", switch="X")
    assert (alias.name, alias.overlay, alias.distribution, alias.switch) == (
        "x",
        "x_turbo._alias",
        "x-turbo",
        "X",
    )


def test_constructing_the_overlay_classes_builds_native_objects():
    assert type(overlay.Graph()) is rdflib_turbo.Graph
    assert type(overlay.Graph(identifier="urn:g")) is rdflib_turbo.Graph
    assert type(overlay.Graph(Store())) is rdflib_turbo.Graph
    assert type(overlay.Dataset()) is rdflib_turbo.Dataset
    assert type(overlay.Dataset(store="Memory")) is rdflib_turbo.Dataset


def test_type_checks_keep_rdflibs_meaning():
    ordinary = rdflib.graph.Graph()
    assert isinstance(ordinary, overlay.Graph) and isinstance(rdflib_turbo.Graph(), overlay.Graph)
    assert not isinstance(ordinary, rdflib_turbo.Graph)
    assert isinstance(rdflib.graph.Dataset(), overlay.Dataset)
    assert not isinstance(rdflib.graph.ConjunctiveGraph(), overlay.Dataset)
    assert isinstance(overlay.Dataset(), overlay.Graph)
    assert not isinstance("graph", overlay.Graph)
    assert issubclass(rdflib.graph.Graph, overlay.Graph)
    assert issubclass(rdflib_turbo.Dataset, overlay.Dataset)
    assert not issubclass(rdflib.graph.Graph, overlay.Dataset)
    assert not issubclass(str, overlay.Graph) and not issubclass(1, overlay.Graph)


def test_a_subclass_of_the_overlay_derives_from_the_real_rdflib_class():
    class Custom(overlay.Graph):
        marker = True

    class CustomDataset(overlay.Dataset):
        pass

    assert Custom.__mro__[1] is rdflib.graph.Graph and type(Custom) is not overlay.OverlayType
    assert CustomDataset.__mro__[1] is rdflib.graph.Dataset
    graph = Custom(store=Memory())
    assert type(graph) is Custom and graph.marker and isinstance(graph, overlay.Graph)
    assert not isinstance(graph, rdflib_turbo.Graph)


@pytest.mark.parametrize(
    ("cls", "args", "kwargs"),
    [
        (overlay.Graph, ("SPARQLStore",), {}),
        (overlay.Graph, (), {"store": Memory()}),
        (overlay.Dataset, (), {"store": "Oxigraph"}),
    ],
)
def test_an_unsupported_store_is_a_typed_error(cls, args, kwargs):
    with pytest.raises(overlay.UnsupportedStoreError) as error:
        cls(*args, **kwargs)
    message = str(error.value)
    assert isinstance(error.value, TypeError)
    assert f"rdflib.{cls.__name__} is served by rdflib-turbo" in message
    assert f"rdflib.graph.{cls.__name__}(store=...)" in message
    assert "RDFLIB_TURBO_ALIAS=0" in message


def test_import_rdflib_is_turbo_by_default():
    code = (
        "import sys, rdflib, rdflib.graph, rdflib_turbo\n"
        "g = rdflib.Graph().parse(data='<urn:s> <urn:p> 1 .', format='turtle')\n"
        "print(rdflib.__turbo__, type(g) is rdflib_turbo.Graph, len(g), "
        "isinstance(rdflib.graph.Graph(), rdflib.Graph), "
        "sys.modules['rdflib'].__file__ == rdflib.graph.__file__.replace('graph.py', '__init__.py'))"
    )
    assert python(code, alias_env())[:2] == (0, "True True 1 True True")


def test_prefixes_and_turtle_work_through_the_alias():
    """The prefix table is built on RDFLib, whose names lead to our own graphs here."""
    code = (
        "import rdflib\n"
        "for kind in rdflib.Graph, rdflib.Dataset:\n"
        "    print(*sorted(prefix for prefix, _ in kind().namespaces()))\n"
        "    graph = kind()\n"
        "    graph.parse(data='@prefix own: <urn:own:> . own:s own:p 1 .', format='turtle')\n"
        "    print(len(graph), dict(graph.namespaces())['own'], kind.__module__)"
    )
    expected = []
    for kind in (rdflib.Graph, rdflib.Dataset):
        expected.append(" ".join(sorted(prefix for prefix, _ in kind().namespaces())))
        expected.append("1 urn:own: rdflib_turbo._alias")
    status, output, error = python(code, alias_env())
    assert (status, output.splitlines()) == (0, expected), error


@pytest.mark.parametrize("switch", ["RDFLIB_TURBO_ALIAS", "TURBO_ALIAS"])
def test_turning_the_alias_off_imports_the_plain_rdflib(switch):
    code = (
        "import sys, rdflib, rdflib.graph\n"
        "print(hasattr(rdflib, '__turbo__'), rdflib.Graph is rdflib.graph.Graph, "
        "'rdflib_turbo' in sys.modules)"
    )
    assert python(code, alias_env(**{switch: "0"}))[:2] == (0, "False True False")


def test_the_startup_hook_loads_no_engine_code():
    code = "import sys; print('rdflib_turbo_alias' in sys.modules, 'rdflib' in sys.modules)"
    assert python(code, alias_env())[:2] == (0, "True False")


def test_the_turbo_commands_force_the_alias_on():
    code = (
        "import sys, types, rdflib_turbo_alias as hook\n"
        "seen = []\n"
        "tool = types.ModuleType('rdflib.tools.rdfpipe')\n"
        "tool.main = lambda: seen.append(__import__('rdflib').__turbo__)\n"
        "sys.modules['rdflib.tools.rdfpipe'] = tool\n"
        "hook.rdfpipe_command()\n"
        "print(seen)"
    )
    assert python(code, alias_env(TURBO_ALIAS="0"))[:2] == (0, "[True]")


@pytest.mark.parametrize(
    ("command", "module"),
    [
        (hook.rdfpipe_command, "rdflib.tools.rdfpipe"),
        (hook.sparqlquery_command, "rdflib.tools.sparqlquery"),
        (hook.csv2rdf_command, "rdflib.tools.csv2rdf"),
        (hook.rdf2dot_command, "rdflib.tools.rdf2dot"),
        (hook.rdfs2dot_command, "rdflib.tools.rdfs2dot"),
        (hook.rdfgraphisomorphism_command, "rdflib.tools.graphisomorphism"),
    ],
)
def test_each_turbo_command_runs_its_rdflib_tool(monkeypatch, command, module):
    calls = []

    class Tool:
        @staticmethod
        def main():
            calls.append(module)

    finders = list(sys.meta_path)
    monkeypatch.setattr(hook.importlib, "import_module", lambda name: Tool)
    monkeypatch.setattr(sys, "meta_path", finders)
    command()
    assert calls == [module] and module in command.__doc__
    assert isinstance(finders[0], AliasFinder) and finders[0].environ == {}


def test_overlay_names_are_closed():
    assert set(overlay.OVERLAID) == {"Graph", "Dataset"}
    assert overlay.NATIVE_STORE_NAMES == {"default", "Memory"}


@pytest.mark.parametrize(
    "first_import",
    [
        "from rdflib_turbo import Graph",
        "from rdflib_turbo import Dataset",
        "from rdflib_turbo.graph import Graph",
        "from rdflib_turbo.store import Store",
        "from rdflib_turbo import Transaction, ValidationError",
    ],
)
def test_native_import_before_rdflib_keeps_the_overlay(first_import):
    code = (
        first_import + "\n"
        "import rdflib, rdflib_turbo\n"
        "assert rdflib.__turbo__ is True\n"
        "assert type(rdflib.Graph()) is rdflib_turbo.Graph\n"
        "assert type(rdflib.Dataset()) is rdflib_turbo.Dataset\n"
        "print('native-first imports work')"
    )
    status, output, error = python(code, alias_env())
    assert (status, output) == (0, "native-first imports work"), error
