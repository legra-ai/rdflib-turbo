"""The functions that a program registers with RDFLib, for native SPARQL.

RDFLib looks a function up at each call, so this does too. Only the names in the table are
kept, for as long as the table stays equal. An ordinary function is called from the native
evaluation. A `raw=True` function wants RDFLib's own expression and context, and an entry of
CUSTOM_EVALS its algebra: a statement that uses them is evaluated by RDFLib. So is a prepared
query that calls a function (ADR 0046). A call has the same rules in both evaluations: `_value`
is the only place that calls an ordinary function.
"""

import json
import os
import sys
import time
import warnings
from contextlib import contextmanager
from functools import cache
from importlib.metadata import entry_points

from rdflib import Literal, URIRef
from rdflib.graph import Graph as RDFLibGraph
from rdflib.namespace import XSD
from rdflib.term import Identifier

# The store imports this module, so these two can still be unfinished here.
from . import _formulas, _reads
from ._operations import _term
from .store import Transaction

_SPARQL = "rdflib.plugins.sparql"
_OPERATORS = f"{_SPARQL}.operators"
# The casts that RDFLib keeps in the table of functions.
_CASTS = tuple(
    XSD[name] for name in ("string", "dateTime", "float", "double", "decimal", "integer", "boolean")
)
# The other casts of the native evaluator. RDFLib's table does not have them.
_NATIVE_CASTS = frozenset(
    str(XSD[name])
    for name in (
        "date time duration yearMonthDuration dayTimeDuration "
        "gYear gYearMonth gMonth gMonthDay gDay"
    ).split()
)
# bounded: one entry for each registered IRI whose function returned a Python value.
_warned = {}
# bounded: one entry for each function that shapes call and that does not exist.
_unknown = set()


class RegisteredFunctionWarning(UserWarning):
    """A function registered with RDFLib returned a Python value instead of an RDF term."""


class UnknownFunctionWarning(UserWarning):
    """The SPARQL of shapes calls a function that does not exist, which is an error in the
    expression: a condition then never holds.
    """


def warn_program(message, category):
    """Warn at the line of the program, not of this package or of pyshacl-turbo."""
    level, frame = 1, sys._getframe()
    ours = {__package__, "pyshacl_turbo"}
    while frame and frame.f_globals.get("__name__", "").partition(".")[0] in ours:
        level, frame = level + 1, frame.f_back
    warnings.warn(message, category, stacklevel=level)


def _is_loading(module):
    """Whether Python has put a module there, but still runs it."""
    return getattr(getattr(module, "__spec__", None), "_initializing", False)


def _table():
    """RDFLib's functions with their raw flag. Without its engine nothing is registered."""
    operators = sys.modules.get(_OPERATORS)
    # Until the module is complete, no other thread can register a function. Waiting for it here
    # could last for ever, for example in a forked child.
    if operators is None or _is_loading(operators):
        return None
    return operators._CUSTOM_FUNCTIONS


def _is_cast(entry):
    return entry[0] is sys.modules[_OPERATORS].default_cast


# A copy of the table and what _own() found in it, for as long as the table is equal to the copy.
_last = None, ((), ())


def _own():
    """The functions of the program with their raw flag, and the casts that it removed."""
    global _last
    table = _table()
    if table is None:
        return (), ()
    # Every statement asks this. Equality looks at each entry, and costs a fraction of the search.
    before, found = _last
    if table != before:
        # A copy, because another thread can register a function meanwhile.
        copy = dict(table)
        # RDFLib never finds a name that is a plain string.
        own = [
            (str(name), entry[1])
            for name, entry in copy.items()
            if isinstance(name, URIRef) and not _is_cast(entry)
        ]
        found = own, [str(name) for name in _CASTS if name not in copy]
        _last = copy, found
    return found


@cache
def _has_evaluation_plugins():
    return bool(entry_points(group="rdf.plugins.sparqleval"))


# The engine that a thread of the parent was loading at the fork. Nobody completes it in the child.
_left_behind = None


def _after_fork():
    global _left_behind
    sparql = sys.modules.get(_SPARQL)
    _left_behind = sparql if _is_loading(sparql) else None


if hasattr(os, "register_at_fork"):
    os.register_at_fork(after_in_child=_after_fork)


# So many seconds a query waits for another thread that loads the engine. It takes a fraction of
# one, but a plugin that is being loaded can itself wait for the query.
_LONGEST_WAIT = 10


def _loads_here(sparql):
    """Whether this thread is loading the engine, so that a plugin of it is asking."""
    frame = sys._getframe()
    while frame:
        if frame.f_code.co_name == "<module>" and frame.f_globals is vars(sparql):
            return True
        frame = frame.f_back
    return False


def _complete_engine():
    """RDFLib's engine with all installed plugins, which it loads as its last step.

    A plugin that asks while it is being loaded gets the engine as it is, as in RDFLib.
    """
    end = time.monotonic() + _LONGEST_WAIT
    while True:
        sparql = sys.modules.get(_SPARQL)
        if sparql is None:
            # Another thread can have started it meanwhile.
            from rdflib.plugins import sparql
        if not _is_loading(sparql) or _loads_here(sparql):
            return sparql
        # Not with an import: that has no time limit, and a child would wait for ever.
        if sparql is _left_behind or time.monotonic() > end:
            raise RuntimeError(
                "This query needs the plugins that are installed for RDFLib's SPARQL engine "
                "(rdf.plugins.sparqleval), but another thread has not finished loading the "
                f"engine, in this process within {_LONGEST_WAIT} seconds or in its parent before "
                "the fork. Import rdflib.plugins.sparql first, before threads or a fork"
            )
        time.sleep(0.001)


def _custom_evals():
    sparql = sys.modules.get(_SPARQL)
    if (sparql is None or _is_loading(sparql)) and _has_evaluation_plugins():
        sparql = _complete_engine()
    # Without such plugins, another thread can still have started to load the engine.
    return sparql is not None and getattr(sparql, "CUSTOM_EVALS", None)


def _names_in(statement):
    """The functions that a text, or RDFLib's algebra of it, calls by their IRI."""
    if isinstance(statement, str):
        from ._native import called_functions

        return set(called_functions(statement))
    names = set()
    parts = [statement.algebra]
    while parts:
        part = parts.pop()
        if isinstance(part, dict):
            if getattr(part, "name", None) == "Function":
                names.add(str(part.iri))
            parts.extend(part.values())
        elif isinstance(part, (list, tuple, set)):
            parts.extend(part)
    return names


def _raw_names():
    own, _ = _own()
    return {name for name, raw in own if raw} if own else ()


def raw_function(statement):
    """The IRI of a `raw=True` function that a statement calls, or None."""
    raw = _raw_names()
    return min(raw & _names_in(statement), default=None) if raw else None


def update_in_rdflib(graph, update, processor, prefixes, bindings, **options):
    """RDFLib's evaluation of an update. A native graph gets all changes or none."""
    loads = None

    def run(target):
        chosen = processor
        if processor == "sparql":
            # RDFLib's engine takes a while to load, and few graphs need it.
            from ._formula_sparql import LocalUpdateProcessor

            chosen = LocalUpdateProcessor(target, loads)
        return RDFLibGraph.update(target, update, chosen, prefixes, bindings, False, **options)

    if _formulas.holds_formulas(graph):
        return run(graph)
    backend = graph.store.backend
    try:
        if processor == "sparql":
            from ._formula_sparql import documents_of

            # Before a transaction opens, because an address can take a while to answer.
            update, loads = documents_of(graph, update, prefixes)
            if any(load.document is not None and load.document.formulas for load in loads):
                _formulas.move_to_memory(graph.store)
                return run(graph)
        if isinstance(backend, Transaction):
            return run(graph)
    except BaseException:
        if isinstance(backend, Transaction):
            backend._native.rollback()
        raise
    with graph.transaction() as transaction:
        return run(transaction)


def evaluates_in_rdflib(graph, statement, processor, prefixes):
    """Whether only RDFLib's own engine can evaluate a statement: for the contents of the
    graph, or for what the program registered.
    """
    if _formulas.holds_formulas(graph):
        return True
    if processor != "sparql" or not (isinstance(statement, str) or hasattr(statement, "algebra")):
        return False
    if _custom_evals():
        return True
    if not _raw_names():
        return False
    prefixes = dict(graph.namespaces()) if prefixes is None else prefixes
    if isinstance(statement, str):
        lines = (f"PREFIX {name}: <{iri}>\n" for name, iri in prefixes.items())
        statement = "".join(lines) + statement
    return raw_function(statement) is not None


def needs_own_evaluation(text):
    """Whether only RDFLib's own engine can evaluate this text, whatever the graph holds."""
    return bool(_custom_evals()) or raw_function(text) is not None


def refuse_raw(statement):
    """For the Store, which has no graph that RDFLib's engine could read."""
    if (name := raw_function(statement)) is not None:
        raise NotImplementedError(
            f"Store cannot call <{name}>, which is registered with raw=True. Query a Graph or a "
            "Dataset over this store, or register the function without raw=True"
        )


def registered():
    """What a native statement needs to call the functions, or None if there are none."""
    own, absent = _own()
    if not own and not absent:
        return None
    # A raw function comes here only if raw_function() missed it. _call then reports it.
    return [name for name, _ in own], absent, _call


def called_in_shapes(names):
    """What an evaluation of shapes needs to call these functions, or None if none of them is
    registered. Native code asks this for each evaluation, with each name in the shapes and
    whether they declare it in JavaScript.
    """
    table = _table()
    found = []
    for name, in_javascript in names:
        entry = None if table is None else table.get(URIRef(name))
        if entry is None:
            if URIRef(name) in _CASTS:
                if table is not None:
                    found.append(name)  # A cast that was removed. _call then gives an error.
            elif not in_javascript and name not in _NATIVE_CASTS:
                _warn_of_unknown(name)
        elif _is_cast(entry):
            continue
        elif entry[1]:
            raise NotImplementedError(
                f"SPARQL in SHACL shapes cannot call <{name}>, which is registered with raw=True. "
                "Register the function without raw=True"
            )
        else:
            found.append(name)
    if not found:
        return None
    from ._native import shape_functions

    return shape_functions(found, _call)


def _warn_of_unknown(name):
    if name in _unknown:
        return
    _unknown.add(name)
    warn_program(
        f"The SPARQL of the shapes calls <{name}>, but there is no such function. The call is an "
        "error in the expression, so a FILTER with it finds nothing. Register the function with "
        "rdflib.plugins.sparql.operators.register_custom_function, or declare it in the shapes "
        "graph as a sh:SPARQLFunction and validate with advanced=True. A function of "
        "ShapesGraph.add_shacl_function is for sh:expression and rules only.",
        UnknownFunctionWarning,
    )


def _argument(record):
    kind, value, datatype, language, direction = record
    if kind == "triple":
        return _term(json.loads(value))
    return _term(
        {
            "type": kind,
            "value": value,
            "datatype": datatype,
            "xml:lang": language,
            "its:dir": direction,
        }
    )


def _call(name, arguments):
    """Call a function as RDFLib does: None is an error in the expression."""
    iri = URIRef(name)
    entry = _table().get(iri)
    if entry is None:
        return None
    function, raw = entry
    if raw:
        raise NotImplementedError(f"<{name}> was registered with raw=True while a query ran")
    return _reads.encode(_value(iri, function, map(_argument, arguments)))


class _Carried(BaseException):
    """A KeyError of a function, which RDFLib would take for an attribute that is absent."""


@contextmanager
def own_exceptions():
    """Give the caller the exception that the function raised."""
    try:
        yield
    except _Carried as carried:
        raise carried.__cause__ from None


def as_native(evaluate):
    """RDFLib's evaluation of an expression. A call of an ordinary function follows the rules of
    a native one, so a prepared query gives the same value as its text.
    """
    from rdflib.plugins.sparql.operators import Function

    return _call_in_rdflib if evaluate is Function else evaluate


def _call_in_rdflib(part, row):
    from rdflib.plugins.sparql.operators import Function
    from rdflib.plugins.sparql.sparql import SPARQLError

    entry = _table().get(part.iri)
    if entry is None or entry[1]:
        return Function(part, row)
    arguments = part.expr or ()
    for argument in arguments:
        if isinstance(argument, SPARQLError):
            raise argument
    try:
        value = _value(part.iri, entry[0], arguments)
    except KeyError as error:
        raise _Carried from error
    if value is None:
        raise SPARQLError(f"<{part.iri}> gives no value")
    return value


def _value(iri, function, arguments):
    """The term that a function gives, or None for an error in the expression."""
    from rdflib.plugins.sparql.sparql import SPARQLError

    try:
        value = function(*arguments)
    except (SPARQLError, TypeError):
        return None
    if value is None or isinstance(value, SPARQLError):
        return None
    return _as_term(iri, function, value)


def _as_term(iri, function, value):
    if isinstance(value, Identifier):
        return value
    literal = Literal(value)
    if _warned.get(iri) is not function:
        _warned[iri] = function
        warn_program(
            f"The function registered as <{iri}> returned the Python type "
            f"{type(value).__name__}, not an RDF term. It is used as {literal.n3()}. "
            "Let the function return rdflib.Literal(...).",
            RegisteredFunctionWarning,
        )
    return literal
