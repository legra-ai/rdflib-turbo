"""The exceptions of the SHACL engine: their bases, and their way out of a worker process."""

import pickle
import subprocess
import sys

import pytest
from rdflib_turbo import _native

BASES = {
    "ValidationFailure": ValueError,
    "SharedValidationFailure": ValueError,
    "ShapeLoadFailure": ValueError,
    "ConstraintLoadFailure": ValueError,
    "ReportableRuntimeFailure": RuntimeError,
    "RuleLoadFailure": _native.shacl.ReportableRuntimeFailure,
    "MalformedDeclaration": ValueError,
    "MalformedShape": _native.MalformedDeclaration,
    "MalformedConstraint": _native.MalformedDeclaration,
    "MalformedRule": _native.MalformedDeclaration,
    "UnknownRuleType": NotImplementedError,
}
WRONG = {
    "sh:and 1": _native.MalformedShape,
    "sh:property [ sh:path [ ex:q ex:v ] ]": _native.MalformedShape,
    "sh:datatype ex:A, ex:B": _native.MalformedConstraint,
    "sh:target [ a ex:NoSelect ]": _native.MalformedConstraint,
    "sh:rule [ a sh:SPARQLRule ]": _native.MalformedRule,
    "sh:rule 1": _native.UnknownRuleType,
    "sh:property [ sh:path ( ex:p ) ]": _native.MalformedDeclaration,
    "sh:property [ sh:path 'x' ]": _native.ShapeLoadFailure,
}


def load(declaration):
    shapes = f"""@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example.org/> .
        ex:NoSelect a sh:SPARQLTargetType .
        ex:S a sh:NodeShape ; {declaration} ."""
    _native.SharedShapes(
        shapes,
        True,
        [],
        _policy=_native.shacl._REGEX_POLICY,
        _comparison_policy=_native.shacl._VALUE_COMPARISON_POLICY,
    )


@pytest.mark.parametrize(("name", "base"), BASES.items())
def test_each_class_can_be_imported_and_pickled(name, base):
    kind = getattr(_native, name)
    assert kind.__bases__ == (base,)
    assert (kind.__module__, kind.__qualname__) == ("rdflib_turbo._native", name)
    if name != "SharedValidationFailure":
        assert getattr(_native.shacl, name) is kind
    copy = pickle.loads(pickle.dumps(kind("text", "link")))
    assert type(copy) is kind and copy.args == ("text", "link")


@pytest.mark.parametrize(("declaration", "kind"), WRONG.items())
def test_a_wrong_declaration_raises_its_class(declaration, kind):
    with pytest.raises(kind) as raised:
        load(declaration)
    assert type(raised.value) is kind


# A script of its own: a new process cannot import this module with --import-mode=importlib.
WORKER = '''
import multiprocessing
import sys
from concurrent.futures import ProcessPoolExecutor

from rdflib_turbo import _native


def load(declaration):
    shapes = f"""@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example.org/> .
        ex:NoSelect a sh:SPARQLTargetType .
        ex:S a sh:NodeShape ; {declaration} ."""
    _native.SharedShapes(
        shapes,
        True,
        [],
        _policy=_native.shacl._REGEX_POLICY,
        _comparison_policy=_native.shacl._VALUE_COMPARISON_POLICY,
    )


def report(call, *args):
    try:
        call(*args)
    except Exception as error:
        print(type(error).__name__, isinstance(error, (ValueError, NotImplementedError)))


if __name__ == "__main__":
    context = multiprocessing.get_context("spawn")
    with ProcessPoolExecutor(1, mp_context=context) as pool:
        for declaration in sys.argv[1:]:
            report(pool.submit(load, declaration).result)
    with context.Pool(1) as pool:
        for declaration in sys.argv[1:]:
            report(pool.apply, load, (declaration,))
'''


def test_an_error_in_a_worker_process_reaches_its_caller(tmp_path):
    script = tmp_path / "worker.py"
    script.write_text(WORKER)
    done = subprocess.run(
        [sys.executable, "-I", script, *WRONG], capture_output=True, text=True, timeout=120
    )
    assert done.returncode == 0, done.stderr
    expected = [f"{kind.__name__} True" for kind in WRONG.values()]
    assert done.stdout.splitlines() == expected * 2
