"""What JavaScript in a shapes graph does, used and unused, against pySHACL 0.40.2.

Every graph runs with `js` and `advanced` on and off. `DIFFERENCES` names each outcome that is
not pySHACL's.
"""

import importlib.util
import json
import os
import subprocess
import sys

import pyshacl
import pyshacl_turbo
import pytest
from pyshacl_turbo._extensions import ExtensionHost
from rdflib import Graph, Literal
from rdflib.namespace import SH

PREFIXES = """
@prefix ex: <http://example.org/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
DATA = PREFIXES + "ex:a ex:p 1 ."
# Every graph has this shape too, so that a run that checks nothing is not taken for a good one.
OTHER = "ex:other a sh:NodeShape ; sh:targetNode ex:a ; sh:property ex:Count . " + (
    "ex:Count sh:path ex:none ; sh:minCount 1 ."
)
LIBRARY = """
function no($value) { return false; }
function noThis($this) { return [{value: $this, message: "js"}]; }
function targets() { return [TermFactory.namedNode("http://example.org/a")]; }
function rule($this) {
  return [[$this, TermFactory.namedNode("http://example.org/made"), $this]];
}
function yes($x) { return $x.lex == "1"; }
function never($x) { return $x.lex != "1"; }
"""
SCRIPT = '[ a sh:JSValidator ; sh:jsFunctionName "no" ; LIB ]'
UNTYPED = '[ sh:jsFunctionName "no" ; LIB ]'
ASK = '[ a sh:SPARQLAskValidator ; sh:ask "ASK { FILTER ($value = 99) }" ]'
SELECT = (
    '[ a sh:SPARQLSelectValidator ; sh:select "SELECT $this WHERE { $this ex:p ?o }" ]'.replace(
        "ex:p", "<http://example.org/p>"
    )
)
NODE = "ex:S a sh:NodeShape ; sh:targetNode ex:a ; "
PROPERTY = "ex:S a sh:PropertyShape ; sh:targetNode ex:a ; sh:path ex:p ; "
FUNCTION = 'ex:f a sh:JSFunction ; sh:returnType xsd:boolean ; sh:jsFunctionName "yes" ; LIB ; '
FUNCTION += "sh:parameter [ sh:path ex:x ] . "
CALL = "FILTER (<http://example.org/f>(?o))"
JS = '[ a sh:JSConstraint ; sh:jsFunctionName "noThis" ; LIB ]'
JS_RULE = '[ a sh:JSRule ; sh:jsFunctionName "rule" ; LIB ]'
JS_TARGET = '[ a sh:JSTarget ; sh:jsFunctionName "targets" ; LIB ]'
MADE = "sh:property [ sh:path ex:made ; sh:maxCount 0 ]"


def component(validators):
    return f"ex:C a sh:ConstraintComponent ; sh:parameter [ sh:path ex:c ] ; {validators} . "


SHAPES = {
    "unused library": "ex:x a sh:JSLibrary .",
    "unused function": FUNCTION,
    "unused constraint": f"ex:x sh:unused {JS} .",
    "unused rule": f"ex:x sh:unused {JS_RULE} .",
    "unused target": f"ex:x sh:unused {JS_TARGET} .",
    "unused target type": "ex:x a sh:JSTargetType ; rdfs:subClassOf sh:Target ; "
    'sh:jsFunctionName "targets" ; LIB .',
    "unused component": component(f"sh:validator {SCRIPT}"),
    "unused component, both": component(f"sh:validator {SCRIPT}, {ASK}"),
    "unused component, one of no language": component(
        f'sh:validator {SCRIPT} ; sh:nodeValidator [ sh:message "x" ]'
    ),
    "constraint": NODE + f"sh:js {JS} .",
    "constraint without a type": NODE + 'sh:js [ sh:jsFunctionName "noThis" ; LIB ] .',
    "constraint, no target": f"ex:S a sh:NodeShape ; sh:js {JS} .",
    "constraint, deactivated": NODE + f"sh:deactivated true ; sh:js {JS} .",
    "target": f"ex:S a sh:NodeShape ; sh:nodeKind sh:Literal ; sh:target {JS_TARGET} .",
    "target, deactivated": "ex:S a sh:NodeShape ; sh:deactivated true ; "
    f"sh:nodeKind sh:Literal ; sh:target {JS_TARGET} .",
    "target type": "ex:T a sh:JSTargetType ; rdfs:subClassOf sh:Target ; "
    'sh:jsFunctionName "targets" ; LIB . '
    "ex:S a sh:NodeShape ; sh:nodeKind sh:Literal ; sh:target [ a ex:T ] .",
    "rule": NODE + f"sh:rule {JS_RULE} ; {MADE} .",
    "rule, deactivated shape": NODE + f"sh:deactivated true ; sh:rule {JS_RULE} .",
    "rule, no target": f"ex:S a sh:NodeShape ; sh:rule {JS_RULE} .",
    "function in a constraint": FUNCTION
    + NODE
    + f'sh:sparql [ sh:select "SELECT $this WHERE {{ $this ?p ?o {CALL} }}" ] .',
    "function in a target": FUNCTION + "ex:S a sh:NodeShape ; sh:nodeKind sh:Literal ; "
    f'sh:target [ a sh:SPARQLTarget ; sh:select "SELECT ?this WHERE {{ ?this ?p ?o {CALL} }}" ] .',
    "function in a rule": FUNCTION
    + NODE
    + "sh:rule [ a sh:SPARQLRule ; sh:construct "
    + f'"CONSTRUCT {{ $this <http://example.org/made> 1 }} WHERE {{ $this ?p ?o {CALL} }}" ] ; {MADE} .',
    "function in a function": FUNCTION
    + "ex:g a sh:SPARQLFunction ; sh:returnType xsd:boolean ; sh:parameter [ sh:path ex:o ] ; "
    + f'sh:ask "ASK {{ {CALL} }}" . '
    + NODE
    + 'sh:sparql [ sh:select "SELECT $this WHERE { $this ?p ?o '
    + 'FILTER (<http://example.org/g>(?o)) }" ] .',
}
ROLES = {"validator": ASK, "nodeValidator": SELECT, "propertyValidator": SELECT}
for role, query in ROLES.items():
    for kind, shape in {"node": NODE, "property": PROPERTY}.items():
        for name, validators in {
            "script": SCRIPT,
            "untyped script": UNTYPED,
            "query, script": f"{query}, {SCRIPT}",
            "script, query": f"{SCRIPT}, {query}",
            "query, untyped script": f"{query}, {UNTYPED}",
        }.items():
            SHAPES[f"{kind}: {role} {name}"] = (
                component(f"sh:{role} {validators}") + shape + "ex:c 1 ."
            )
for kind, shape in {"node": NODE, "property": PROPERTY}.items():
    SHAPES[f"{kind}: role script, ask"] = (
        component(f"sh:nodeValidator {SCRIPT} ; sh:propertyValidator {SCRIPT} ; sh:validator {ASK}")
        + shape
        + "ex:c 1 ."
    )
    other = "property" if kind == "node" else "node"
    for name, role in {"role": f"{kind}Validator", "validator": "validator"}.items():
        SHAPES[f"{kind}: other role in SPARQL, {name} script"] = (
            component(f"sh:{other}Validator {SELECT} ; sh:{role} {SCRIPT}") + shape + "ex:c 1 ."
        )

MODES = [(js, advanced) for js in (False, True) for advanced in (False, True)]
HAS_ENGINE = importlib.util.find_spec("pyduktape2") is not None
ONE = ["C", "MinCount"]
RUNS_VALIDATOR = hasattr(ExtensionHost, "runs_validator")
NAMES_TARGET = importlib.util.find_spec("pyshacl_turbo._one_graph") is not None


def differences():
    """Outcomes that differ from pySHACL's, with the reason."""
    found = {}
    # pySHACL raises a bare KeyError. A newer pyshacl-turbo says that the target needs JavaScript.
    if NAMES_TARGET:
        found["target", False, True] = "ReportableRuntimeError"
    for kind in ("node", "property"):
        # pySHACL raises: "Validator must be of type sh:SPARQLSelectValidator or
        # sh:SPARQLAskValidator". A validator in JavaScript is not suitable for a processor of
        # SPARQL (SHACL 1.0, section 6.2.3), so sh:validator is used.
        for js, advanced in MODES:
            found[f"{kind}: role script, ask", js, advanced] = ONE
            # Only the one in JavaScript suits the shape. It runs with js=True. An older
            # pyshacl-turbo cannot run it, and says so.
            for name in ("role", "validator"):
                found[f"{kind}: other role in SPARQL, {name} script", js, advanced] = (
                    ["MinCount"] if not js else ONE if RUNS_VALIDATOR else "NotImplementedError"
                )
        # pySHACL takes a random one of the two and fails when that is the one in JavaScript.
        # With JavaScript enabled an older pyshacl-turbo is random too, so it is skipped.
        for name in ("query, script", "script, query", "query, untyped script"):
            for role in ROLES:
                fits = role in ("validator", f"{kind}Validator")
                for js, advanced in MODES:
                    found[f"{kind}: {role} {name}", js, advanced] = (
                        None if js and not RUNS_VALIDATOR else ONE if fits else ["MinCount"]
                    )
    return found


DIFFERENCES = differences()


def outcome(package, shapes, library, **options):
    shapes = shapes.replace("LIB", f'sh:jsLibrary [ sh:jsLibraryURL "{library}"^^xsd:anyURI ]')
    try:
        _, report, _ = package.validate(
            Graph().parse(data=DATA, format="turtle"),
            shacl_graph=Graph().parse(data=PREFIXES + shapes + OTHER, format="turtle"),
            **options,
        )
    except Exception as error:
        return type(error).__name__
    if not isinstance(report, Graph):
        return type(report).__name__
    components = report.objects(None, SH.sourceConstraintComponent)
    return sorted(
        str(c).rsplit("/")[-1].rsplit("#")[-1].replace("ConstraintComponent", "")
        for c in components
    )


@pytest.fixture(scope="module")
def library(tmp_path_factory):
    file = tmp_path_factory.mktemp("js") / "library.js"
    file.write_text(LIBRARY)
    return file.as_uri()


@pytest.mark.parametrize(("js", "advanced"), MODES)
@pytest.mark.parametrize("name", SHAPES)
def test_javascript_does_what_it_does_in_pyshacl(name, js, advanced, library):
    if js and not HAS_ENGINE:
        pytest.skip("pyduktape2 is not installed")
    expected = DIFFERENCES.get((name, js, advanced), ...)
    if expected is None:
        pytest.skip("needs a newer pyshacl-turbo")
    if expected is ...:
        expected = outcome(pyshacl, SHAPES[name], library, js=js, advanced=advanced)
    assert outcome(pyshacl_turbo, SHAPES[name], library, js=js, advanced=advanced) == expected


@pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")
@pytest.mark.parametrize("name", [name for name in SHAPES if name.startswith("function in")])
def test_what_a_function_returns_decides(name, library):
    """The function is called with 1, the value of ex:p."""
    result = {
        "function in a constraint": "SPARQL",
        "function in a target": "NodeKind",
        "function in a rule": "MaxCount",
        "function in a function": "SPARQL",
    }[name]
    options = {"js": True, "advanced": True}
    never = SHAPES[name].replace('"yes"', '"never"')
    for package in (pyshacl, pyshacl_turbo):
        assert outcome(package, SHAPES[name], library, **options) == sorted(["MinCount", result])
        assert outcome(package, never, library, **options) == ["MinCount"]


UNUSED = [name for name in SHAPES if name.startswith("unused") and "no language" not in name]


@pytest.mark.parametrize("advanced", [False, True])
@pytest.mark.parametrize(
    "name",
    [
        *UNUSED,
        *(name for name in SHAPES if "query" in name),
        "node: role script, ask",
        "property: role script, ask",
        "constraint, deactivated",
    ],
)
def test_the_python_route_is_not_started(name, advanced, library):
    shapes = SHAPES[name].replace(
        "LIB", f'sh:jsLibrary [ sh:jsLibraryURL "{library}"^^xsd:anyURI ]'
    )
    graph = Graph().parse(data=PREFIXES + shapes, format="turtle")
    assert not pyshacl_turbo.compile_shapes(graph, advanced=advanced)._native.uses_extensions


@pytest.mark.parametrize("js", [False, True])
@pytest.mark.parametrize("kind", ["node", "property"])
def test_one_result_beside_a_registered_function(kind, js, library):
    """A function in Python starts the route by itself."""
    if js and not HAS_ENGINE:
        pytest.skip("pyduktape2 is not installed")
    shapes = SHAPES[f"{kind}: role script, ask"].replace(
        "LIB", f'sh:jsLibrary [ sh:jsLibraryURL "{library}"^^xsd:anyURI ]'
    )
    graph = pyshacl_turbo.ShapesGraph(Graph().parse(data=PREFIXES + shapes, format="turtle"))
    graph.add_shacl_function("http://example.org/python", lambda _data: Literal(True), [])
    _, report, _ = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"), shacl_graph=graph, js=js
    )
    assert len(list(report.objects(None, SH.sourceConstraintComponent))) == 1


@pytest.mark.parametrize("name", [n for n in SHAPES if "other role" in n])
def test_the_log_says_which_constraint_is_ignored(name, library, caplog):
    assert outcome(pyshacl_turbo, SHAPES[name], library) == ["MinCount"]
    warnings = [r.getMessage() for r in caplog.records if r.name == "rdflib_turbo.shacl"]
    assert len(warnings) == 1
    assert "<http://example.org/C> is ignored" in warnings[0]
    assert "js=True" in warnings[0]
    if HAS_ENGINE:
        caplog.clear()
        outcome(pyshacl_turbo, SHAPES[name], library, js=True)
        assert not [r for r in caplog.records if r.name == "rdflib_turbo.shacl"]


def all_outcomes(library):
    names = [n for n in SHAPES if "query" in n or "role script" in n or "other role" in n]
    return {n: outcome(pyshacl_turbo, SHAPES[n], library) for n in names}


def test_the_result_does_not_depend_on_the_process(library):
    """Sets of RDFLib terms have another order in each process."""
    seen = set()
    for seed in range(20):
        run = subprocess.run(
            [sys.executable, __file__, library],
            env={**os.environ, "PYTHONHASHSEED": str(seed)},
            capture_output=True,
            text=True,
            check=True,
        )
        seen.add(run.stdout)
    assert [json.loads(text) for text in seen] == [
        {name: DIFFERENCES[name, False, False] for name in all_outcomes(library)}
    ]


if __name__ == "__main__":
    print(json.dumps(all_outcomes(sys.argv[1])))
