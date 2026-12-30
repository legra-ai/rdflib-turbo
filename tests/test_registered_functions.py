"""Functions that a program registers with RDFLib are called in SPARQL, as RDFLib calls them."""

import sys
import threading
import warnings
from datetime import datetime
from decimal import Decimal

import pytest
from rdflib import RDFS, XSD, BNode, Literal, URIRef
from rdflib import Dataset as OriginalDataset
from rdflib import Graph as OriginalGraph
from rdflib.plugins.sparql import CUSTOM_EVALS, operators, prepareQuery
from rdflib.plugins.sparql.evaluate import evalBGP
from rdflib.plugins.sparql.operators import (
    custom_function,
    register_custom_function,
    unregister_custom_function,
)
from rdflib.plugins.sparql.sparql import SPARQLError
from rdflib_turbo import Graph, RegisteredFunctionWarning, Store, StoreDataset, _functions

PREFIX = "PREFIX : <urn:f:> PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> "
DATA = "@prefix : <urn:f:> . :a :p 1 . :b :p 2 ."
SECONDS = 20


@pytest.fixture(autouse=True)
def restored_tables():
    functions, evals = dict(operators._CUSTOM_FUNCTIONS), dict(CUSTOM_EVALS)
    yield
    for table, before in ((operators._CUSTOM_FUNCTIONS, functions), (CUSTOM_EVALS, evals)):
        table.clear()
        table.update(before)


def register(name, function, **options):
    register_custom_function(URIRef(f"urn:f:{name}"), function, override=True, **options)
    return function


def graph(factory=Graph):
    return factory().parse(data=DATA, format="turtle")


def raising(error):
    def function(*arguments):
        raise error

    return function


def answers(source, text, **options):
    result = source.query(PREFIX + text if isinstance(text, str) else text, **options)
    if result.type == "ASK":
        return result.askAnswer
    if result.type == "CONSTRUCT":
        return sorted(result.graph)
    return sorted((tuple(row) for row in result), key=repr)


def within_time(call):
    """The outcome of a call in a thread, or a failure if it hangs."""
    outcome = []

    def run():
        try:
            outcome.append(call())
        except Exception as error:
            outcome.append(error)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    thread.join(SECONDS)
    assert outcome, "the query hangs"
    return outcome[0]


class Named:
    def __str__(self):
        return "named"


class Nameless:
    def __str__(self):
        raise ValueError("no text")


QUERIES = {
    "bind": "SELECT ?x ?t { ?x :p ?v BIND(:twice(?v) AS ?t) }",
    "select": "SELECT (:twice(?v) AS ?t) { ?x :p ?v }",
    "filter": "SELECT ?x { ?x :p ?v FILTER(:twice(?v) > 2) }",
    "nested": "SELECT ?t { ?x :p ?v BIND(:twice(:twice(?v)) AS ?t) }",
    "two-arguments": "SELECT ?x ?t { ?x :p ?v BIND(:second(?x, ?v) AS ?t) }",
    "having": "SELECT ?x { ?x :p ?v } GROUP BY ?x HAVING(:twice(SUM(?v)) > 2)",
    "group-by": "SELECT (COUNT(*) AS ?n) { ?x :p ?v } GROUP BY (:twice(?v) AS ?k)",
    "order-by": "SELECT ?x { ?x :p ?v } ORDER BY :negative(?v) LIMIT 1",
    "sum": "SELECT (SUM(:twice(?v)) AS ?t) { ?x :p ?v }",
    "max": "SELECT (MAX(:twice(?v)) AS ?t) { ?x :p ?v }",
    "ask": "ASK { ?x :p ?v FILTER(:twice(?v) = 4) }",
    "construct": "CONSTRUCT { ?x :q ?t } { ?x :p ?v BIND(:twice(?v) AS ?t) }",
    "exists": "SELECT ?x { ?x :p ?v FILTER EXISTS { ?x :p ?w FILTER(:twice(?w) > 2) } }",
    "unknown": "SELECT ?x ?t { ?x :p ?v BIND(:unknown(?v) AS ?t) }",
    "unknown-filter": "SELECT ?x { ?x :p ?v FILTER(:unknown(?v)) }",
    "refused": "SELECT ?x ?t { ?x :p ?v BIND(:refused(?v) AS ?t) }",
    "refused-coalesce": "SELECT ?t { ?x :p ?v BIND(COALESCE(:refused(?v), 9) AS ?t) }",
    "refused-or": "SELECT ?x { ?x :p ?v FILTER(:refused(?v) || true) }",
    "type-error": "SELECT ?x ?t { ?x :p ?v BIND(:typed(?v) AS ?t) }",
    "none": "SELECT ?x ?t { ?x :p ?v BIND(:none(?v) AS ?t) }",
    "blank": "SELECT ?x { ?x :p ?v FILTER(isBlank(:blank(?v))) }",
    "iri": "SELECT ?t { ?x :p ?v BIND(:iri(?v) AS ?t) }",
}


@pytest.fixture
def functions():
    register("twice", lambda value: Literal(int(value) * 2))
    register("negative", lambda value: Literal(-int(value)))
    register("second", lambda first, second: second)
    register("refused", raising(SPARQLError("no")))
    register("typed", raising(TypeError("no")))
    register("none", lambda value: None)
    register("blank", lambda value: BNode("node"))
    register("iri", lambda value: URIRef(f"urn:f:{value}"))


@pytest.mark.parametrize("text", QUERIES.values(), ids=QUERIES)
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_registered_functions_answer_as_in_rdflib(functions, factory, text):
    original = OriginalDataset if factory is StoreDataset else OriginalGraph
    assert answers(graph(factory), text) == answers(graph(original), text)


def test_the_low_level_store_calls_registered_functions(functions):
    store = Store().parse(data=DATA)
    assert answers(store, "SELECT ?x { ?x :p ?v FILTER(:twice(?v) > 2) }") == [(URIRef("urn:f:b"),)]
    store.update(PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:twice(?v) AS ?t) }")
    assert len(store) == 4


def test_a_function_without_arguments_is_called():
    """RDFLib 7.6.0 cannot call one: it unpacks None as the arguments, which is an error."""
    register("nothing", lambda: Literal("called"))
    text = "SELECT (:nothing() AS ?t) {}"
    assert answers(graph(OriginalGraph), text) == []
    for query in (text, prepareQuery(PREFIX + text)):
        assert answers(graph(), query) == [(Literal("called"),)]


def test_the_decorator_registers_too():
    @custom_function(URIRef("urn:f:decorated"))
    def decorated(value):
        return Literal(f"<{value}>")

    assert answers(graph(), "SELECT (:decorated(1) AS ?t) {}") == [(Literal("<1>"),)]


def test_arguments_are_the_terms_of_the_data():
    seen = []
    register("see", lambda *terms: seen.extend(terms))
    source = Graph().parse(
        data='<urn:s> <urn:p> "01"^^<http://www.w3.org/2001/XMLSchema#integer>, "x"@en, _:b .',
        format="turtle",
    )
    answers(source, "SELECT * { ?s <urn:p> ?o FILTER(:see(?s, ?o)) }")
    assert set(seen) == {URIRef("urn:s"), *source.objects()}
    assert "01" in {str(term) for term in seen}


# Not valid, or not in the canonical form: a correction would hide what the data has.
EXACT = [
    Literal(text, datatype=datatype, normalize=False)
    for text, datatype in [
        ("True", XSD.boolean),
        ("1e-07", XSD.decimal),
        ("abc", XSD.integer),
        ("01", XSD.integer),
        ("1e0", XSD.double),
        ("2020-01-02T03:04:05.000Z", XSD.dateTime),
    ]
]
GIVEN_BACK = {
    "the-argument": lambda value: value,
    "an-equal-term": lambda value: Literal(str(value), datatype=value.datatype, normalize=False),
}


@pytest.mark.parametrize("value", EXACT, ids=str)
@pytest.mark.parametrize("function", GIVEN_BACK.values(), ids=GIVEN_BACK)
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_an_argument_that_is_given_back_stays_as_it_is(factory, function, value):
    register("same", function)
    original = OriginalDataset if factory is StoreDataset else OriginalGraph
    source, expected = factory(), original()
    for each in (source, expected):
        each.add((URIRef("urn:f:a"), URIRef("urn:f:p"), value))
    for text in (
        "SELECT (:same(?v) AS ?t) { ?x :p ?v }",
        "SELECT ?t { ?x :p ?v BIND(:same(?v) AS ?t) }",
        "SELECT ?t { ?x :p ?v BIND(:same(:same(?v)) AS ?t) }",
        "SELECT ?v { ?x :p ?v FILTER(:same(?v) = ?v) }",
        "SELECT ?v { ?x :p ?v FILTER(sameTerm(:same(?v), ?v)) }",
        "SELECT (MAX(:same(?v)) AS ?t) { ?x :p ?v }",
        "SELECT (SAMPLE(:same(?v)) AS ?t) { ?x :p ?v }",
    ):
        assert answers(source, text) == answers(expected, text) == [(value,)], text
    # A condition judges the value as it judges the same value in the data.
    text = "SELECT ?v { ?x :p ?v FILTER(%s) }"
    assert answers(source, text % ":same(?v)") == answers(source, text % "?v")
    source.update(PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:same(?v) AS ?t) }")
    assert list(source.objects(None, URIRef("urn:f:q"))) == [value]


@pytest.mark.parametrize("argument", ["?nope", "1/0", ":refused(?v)", "?v, ?nope"])
def test_a_function_is_not_called_with_an_argument_that_has_an_error(functions, argument):
    calls = []
    register("log", lambda *terms: calls.append(terms) or Literal(True))
    assert answers(graph(), f"SELECT ?x {{ ?x :p ?v FILTER(:log({argument})) }}") == []
    assert calls == []


@pytest.mark.parametrize("error", [ValueError("mine"), KeyError("mine"), KeyboardInterrupt()])
@pytest.mark.parametrize(
    "text",
    [
        "SELECT ?t { ?x :p ?v BIND(:bad(?v) AS ?t) }",
        "SELECT ?x { ?x :p ?v FILTER(COALESCE(:bad(?v), true)) }",
        "SELECT (SUM(:bad(?v)) AS ?t) { ?x :p ?v }",
        "ASK { ?x :p ?v FILTER(:bad(?v)) }",
    ],
)
def test_other_exceptions_reach_the_caller_unchanged(error, text):
    calls = []

    def bad(value):
        calls.append(value)
        raise error

    register("bad", bad)
    with pytest.raises(type(error)) as caught:
        answers(graph(), text)
    assert caught.value is error
    assert len(calls) == 1


@pytest.mark.parametrize("text", ["STR(:bad(1))", ":bad(1) + 1", "IF(:bad(1), 1, 2)"])
def test_a_key_error_inside_an_expression_is_not_lost(text):
    """RDFLib 7.6.0 takes it for a missing part of its algebra: STR gives "None"."""
    register("bad", raising(KeyError("mine")))
    with pytest.raises(KeyError, match="mine"):
        answers(graph(), f"SELECT ({text} AS ?t) {{}}")


# Python values


VALUES = [
    7,
    True,
    "text",
    1.5,
    Decimal("1.50"),
    datetime(2020, 1, 2, 3, 4, 5),
    Named(),
]


@pytest.mark.parametrize("value", VALUES, ids=lambda value: type(value).__name__)
@pytest.mark.parametrize(
    "text",
    [
        "SELECT (:python(?v) AS ?t) { ?x :p ?v }",
        "SELECT ?t { ?x :p ?v BIND(:python(?v) AS ?t) }",
        "SELECT ?t { ?x :p ?v BIND(:python(?v) AS ?t) } ORDER BY :python(?v)",
        "SELECT (MAX(:python(?v)) AS ?t) { ?x :p ?v }",
        "CONSTRUCT { ?x :q ?t } { ?x :p ?v BIND(:python(?v) AS ?t) }",
        "SELECT ?t { ?x :p ?v BIND(:python(?v) AS ?t) FILTER(:python(?v) = ?t) }",
    ],
    ids=["select", "bind", "order-by", "max", "construct", "filter"],
)
def test_a_python_value_becomes_a_literal(value, text):
    register("python", lambda argument: value)
    with pytest.warns(RegisteredFunctionWarning):
        rows = answers(graph(), text)
    assert rows
    assert {row[-1] for row in rows} == {Literal(value)}


def test_a_python_truth_value_works_in_a_filter():
    register("python", lambda value: int(value) > 1)
    with pytest.warns(RegisteredFunctionWarning):
        rows = answers(graph(), "SELECT ?x { ?x :p ?v FILTER(:python(?v)) }")
    assert rows == [(URIRef("urn:f:b"),)]


def test_the_warning_comes_once_for_a_function_and_names_the_repair():
    register("python", lambda value: 7)
    text = "SELECT ?t { ?x :p ?v BIND(:python(?v) AS ?t) }"
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        answers(graph(), text)
        answers(graph(), text)
        first = len(caught)
        register("python", lambda value: "other")
        answers(graph(), text)
    assert (first, len(caught)) == (1, 2)
    assert caught[0].filename == __file__
    message = str(caught[0].message)
    for part in ("urn:f:python", "int", "return rdflib.Literal(...)"):
        assert part in message


def test_an_error_in_the_conversion_reaches_the_caller():
    register("python", lambda value: Nameless())
    with pytest.raises(ValueError, match="no text"):
        answers(graph(), "SELECT (:python(1) AS ?t) {}")


# Registration


def test_every_query_sees_the_current_registration():
    text = "SELECT ?x { ?x :p ?v FILTER(:late(?v)) }"
    prepared = prepareQuery(PREFIX + text)
    source = graph()
    everything = [(URIRef("urn:f:a"),), (URIRef("urn:f:b"),)]
    for query in (text, prepared):
        assert answers(source, query) == []
        register("late", lambda value: Literal(int(value) == 1))
        assert answers(source, query) == everything[:1]
        register("late", lambda value: Literal(True))
        assert answers(source, query) == everything
        unregister_custom_function(URIRef("urn:f:late"))
        assert answers(source, query) == []


def test_a_registration_that_changes_to_raw_is_seen():
    text = "SELECT ?x { ?x :p ?v FILTER(:same(?v)) }"
    seen = []

    def same(*arguments):
        seen.append(len(arguments))
        return Literal(True)

    for options, arguments in (({}, 1), ({"raw": True}, 2), ({}, 1)):
        register("same", same, **options)
        assert len(answers(graph(), text)) == 2
        assert set(seen) == {arguments}
        seen.clear()


def test_a_function_replaced_during_a_query_is_used_from_then_on():
    register("other", lambda value: Literal("old"))
    register("replace", lambda value: register("other", lambda _: Literal("new")) and value)
    text = "SELECT ?t { ?x :p ?v BIND(:replace(?v) AS ?w) BIND(:other(?w) AS ?t) }"
    assert set(answers(graph(), text)) == {(Literal("new"),)}
    register("remove", lambda value: unregister_custom_function(URIRef("urn:f:other")) or value)
    text = "SELECT ?t { VALUES ?v { 1 } BIND(:remove(?v) AS ?w) BIND(:other(?w) AS ?t) }"
    assert answers(graph(), text) == []


@pytest.mark.parametrize("name", ["integer", "string", "boolean", "double", "date"])
def test_a_cast_can_be_replaced(name):
    register_custom_function(XSD[name], lambda value: Literal("mine"), override=True)
    for text in (
        f"SELECT (xsd:{name}('1') AS ?t) {{}}",
        f"SELECT (MIN(xsd:{name}(?v)) AS ?t) {{ ?x :p ?v }}",
        f"SELECT (GROUP_CONCAT(DISTINCT xsd:{name}(?v)) AS ?t) {{ ?x :p ?v }}",
    ):
        assert answers(graph(), text) == [(Literal("mine"),)]
    assert answers(graph(), f"ASK {{ FILTER(xsd:{name}('1') = 'mine') }}") is True


@pytest.mark.parametrize("name", ["integer", "string"])
def test_a_removed_cast_is_an_error_in_the_expression(name):
    text = f"SELECT (xsd:{name}('5') AS ?t) (GROUP_CONCAT(xsd:{name}('5')) AS ?u) {{}}"
    assert answers(graph(), text)[0][0] is not None
    unregister_custom_function(XSD[name])
    assert answers(graph(), f"SELECT (COALESCE(xsd:{name}('5'), 9) AS ?t) {{}}") == [(Literal(9),)]


def test_a_function_in_an_aggregate_is_called_once_for_each_row():
    for aggregate in ("MIN", "MAX", "SUM", "AVG", "SAMPLE", "COUNT", "GROUP_CONCAT"):
        calls = []
        register("count", lambda value, calls=calls: calls.append(value) or value)
        answers(graph(), f"SELECT ({aggregate}(:count(?v)) AS ?t) {{ ?x :p ?v }}")
        assert len(calls) == (1 if aggregate == "SAMPLE" else 2), aggregate


# Cases of RDFLib's own tests (test_issue274, test_sparql) and of its example custom_eval


@pytest.mark.parametrize("arguments", ["42", '42, "hello", "world"'])
def test_a_wrong_number_of_arguments_is_an_error_in_the_expression(arguments):
    register("two", lambda first, second: Literal(f"{first} {second}"))
    for factory in (Graph, OriginalGraph):
        text = f"SELECT (COALESCE(:two({arguments}), 'error') AS ?t) (:two(42, 'hello') AS ?u) {{}}"
        assert answers(graph(factory), text) == [(Literal("error"), Literal("42 hello"))]


@pytest.mark.parametrize("raw", [False, True])
def test_prefixes_and_values_can_be_given_with_the_query(raw):
    if raw:
        register("two", lambda e, c: Literal(f"{e.expr[0]} {e.expr[1]}"), raw=True)
    else:
        register("two", lambda first, second: Literal(f"{first} {second}"))
    text = "SELECT (ex:two(?given, xsd:string('hello')) AS ?t) {}"
    options = {
        "initNs": {"ex": "urn:f:", "rdfs": RDFS, "xsd": XSD},
        "initBindings": {"given": Literal(42)},
    }
    for factory in (Graph, StoreDataset, OriginalGraph):
        for query in (text, prepareQuery(text, initNs=options["initNs"])):
            rows = graph(factory).query(query, **options)
            assert [row.t for row in rows] == [Literal("42 hello")]


def test_a_name_registered_as_plain_text_is_not_found():
    register_custom_function("urn:f:text", lambda value: value)
    register_custom_function(str(XSD.integer), lambda value: Literal("mine"))
    for factory in (Graph, OriginalGraph):
        text = "SELECT (COALESCE(:text(1), 'error') AS ?t) (xsd:integer('5') AS ?u) {}"
        assert answers(graph(factory), text) == [(Literal("error"), Literal(5))]


@pytest.mark.parametrize("read", [len, list])
def test_an_exception_of_custom_evals_reaches_the_caller(read):
    def evaluate(context, part):
        if part.name == "Extend":
            raise RuntimeError("TEST ERROR")
        raise NotImplementedError

    CUSTOM_EVALS["test"] = evaluate
    with pytest.raises(RuntimeError, match="TEST ERROR"):
        read(graph().query(PREFIX + "SELECT ?t { BIND(:function() AS ?t) }"))


@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_custom_evals_can_change_a_pattern_and_use_a_path(factory):
    def subclasses(context, part):
        if part.name != "BGP":
            raise NotImplementedError
        triples = []
        for subject, predicate, value in part.triples:
            between = BNode()
            triples += [(subject, predicate, between), (between, RDFS.subClassOf * "*", value)]
        return evalBGP(context, triples)

    source = factory().parse(
        data="@prefix : <urn:f:> . @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . "
        ":ann a :Person . :Person rdfs:subClassOf :Agent .",
        format="turtle",
    )
    text = "SELECT ?x { ?x a :Agent }"
    assert answers(source, text) == []
    CUSTOM_EVALS["test"] = subclasses
    assert answers(source, text) == [(URIRef("urn:f:ann"),)]


# A subquery beside few rows. RDFLib evaluates most forms again for each row outside, with its
# values, and so do we. A function that counts its calls would show any other number.

BESIDE = {
    "filter": "{ SELECT ?k ?v { ?i :key ?k ; :value ?v FILTER(CALL(?v) >= 0) } }",
    "bind": "{ SELECT ?k ?n { ?i :key ?k ; :value ?v BIND(CALL(?v) AS ?n) } }",
    "projection": "{ SELECT ?k (CALL(?v) AS ?n) { ?i :key ?k ; :value ?v } }",
    "aggregate": "{ SELECT ?k (SUM(CALL(?v)) AS ?n) { ?i :key ?k ; :value ?v } GROUP BY ?k }",
    "distinct": "{ SELECT DISTINCT ?k ?n { ?i :key ?k ; :value ?v BIND(CALL(?v) AS ?n) } }",
    "nested": "{ SELECT ?k ?n { { SELECT ?k ?n { ?i :key ?k ; :value ?v BIND(CALL(?v) AS ?n) } } } }",
    "optional": "OPTIONAL { SELECT ?k ?n { ?i :key ?k ; :value ?v BIND(CALL(?v) AS ?n) } }",
    "minus": "{ SELECT ?k ?v { ?i :key ?k ; :value ?v MINUS { ?i :value ?v FILTER(CALL(?v) < 0) } } }",
}


@pytest.mark.parametrize("name", [URIRef("urn:f:count"), XSD.integer], ids=["own", "cast"])
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
@pytest.mark.parametrize("subquery", BESIDE.values(), ids=BESIDE)
def test_a_subquery_with_a_function_is_evaluated_as_often_as_in_rdflib(subquery, factory, name):
    # Three rows outside, two of them with the same key.
    data = ":x :wants 1 . :y :wants 1 . :z :wants 2 .\n" + "\n".join(
        f":i{number} :key {number % 20} ; :value {number} ." for number in range(40)
    )
    text = "SELECT ?o ?k ?v ?n { ?o :wants ?k " + subquery.replace("CALL", f"<{name}>") + " }"

    def run(kind):
        calls = []

        def next_number(value):
            calls.append(value.toPython())
            return Literal(int(value) + 1)

        register_custom_function(name, next_number, override=True)
        source = kind().parse(data="@prefix : <urn:f:> .\n" + data, format="turtle")
        return answers(source, text), sorted(calls)

    expected = run(OriginalGraph)
    assert expected[0] and expected[1]
    assert run(factory) == expected


# Prepared queries, updates and transactions


@pytest.mark.parametrize("text", QUERIES.values(), ids=QUERIES)
def test_prepared_queries_call_registered_functions(functions, text):
    prepared = prepareQuery(PREFIX + text)
    expected = answers(graph(), text)
    assert answers(graph(), prepared) == expected == answers(graph(OriginalGraph), prepared)


RETURNS = {
    "integer": lambda value: 7,
    "truth value": lambda value: int(value) > 1,
    "object": lambda value: Named(),
    "none": lambda value: None,
    "invalid": lambda value: Literal("True", datatype=XSD.boolean, normalize=False),
    "exception object": lambda value: SPARQLError("returned"),
    "SPARQLError": raising(SPARQLError("mine")),
    "TypeError": raising(TypeError("mine")),
    "ValueError": raising(ValueError("mine")),
    "KeyError": raising(KeyError("mine")),
    "no text": lambda value: Nameless(),
}


TRUE = Literal("true", datatype=XSD.boolean)
SAME_TERM = "IF(sameTerm(:g(:f(?v)), 7), 'seven', 'other')"
# Where RDFLib's evaluator differs with the value that it got: what the text gives, and what the
# prepared query gives. The README names these differences.
DIFFERENT = {
    # A comparison of a boolean with a number.
    ("IF(:g(:f(?v)) = 7, 'seven', 'other')", "invalid"): (None, Literal("other")),
    # A condition on a boolean with an invalid text.
    ("BOUND(?v) && :f(?v)", "invalid"): (None, TRUE),
    # sameTerm of an error.
    (SAME_TERM, "none"): (None, Literal("other")),
    (SAME_TERM, "exception object"): (None, Literal("other")),
    (SAME_TERM, "SPARQLError"): (None, Literal("other")),
    (SAME_TERM, "TypeError"): (None, Literal("other")),
}


def outcome(factory, query):
    try:
        return answers(graph(factory), query)
    except Exception as error:
        return type(error), str(error)


@pytest.mark.parametrize("returns", RETURNS)
@pytest.mark.parametrize(
    "expression",
    [
        ":f(?v)",
        "STR(:f(?v))",
        "COALESCE(:f(?v), 'other')",
        ":f(1/0)",
        ":f(?unbound)",
        ":g(:f(?v))",
        "IF(:g(:f(?v)) = 7, 'seven', 'other')",
        SAME_TERM,
        "BOUND(?v) && :f(?v)",
    ],
)
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_a_prepared_query_has_the_rules_of_its_text(expression, returns, factory):
    register("f", RETURNS[returns])
    register("g", lambda value: value)
    text = f"SELECT ?x ({expression} AS ?t) {{ ?x :p ?v }}"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RegisteredFunctionWarning)
        found = outcome(factory, text), outcome(factory, prepareQuery(PREFIX + text))
    if (expression, returns) in DIFFERENT:
        rows = [
            [(URIRef(f"urn:f:{x}"), value) for x in "ab"]
            for value in DIFFERENT[expression, returns]
        ]
        assert found == tuple(rows)
    else:
        assert found[0] == found[1]


@pytest.mark.parametrize("expression", [":f(?v)", ":f(1/0)", ":f(?unbound)", "STR(:f(1/0))"])
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_a_prepared_query_cannot_order_several_errors(expression, factory):
    """RDFLib compares two Nones, also for an error without a function, such as `1/0`."""
    register("f", lambda value: Literal(-int(value)))
    text = f"SELECT ?x {{ ?x :p ?v }} ORDER BY {expression}"
    everything = [(URIRef("urn:f:a"),), (URIRef("urn:f:b"),)]
    assert outcome(factory, text) == everything
    prepared = outcome(factory, prepareQuery(PREFIX + text))
    if expression == ":f(?v)":
        assert prepared == everything
    else:
        assert prepared[0] is TypeError


@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_an_update_calls_registered_functions(functions, factory):
    source = graph(factory)
    source.update(PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:twice(?v) AS ?t) }")
    assert sorted(source.objects(None, URIRef("urn:f:q"))) == [Literal(2), Literal(4)]


@pytest.mark.parametrize("options", [{}, {"raw": True}], ids=["native", "raw"])
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_an_update_with_a_failing_function_changes_nothing(factory, options):
    register("bad", raising(ValueError("mine")), **options)
    source = graph(factory)
    with pytest.raises(ValueError, match="mine"):
        source.update(
            PREFIX + "INSERT DATA { :z :p 3 } ; "
            "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:bad(?v) AS ?t) }"
        )
    assert len(source) == 2


# The evaluation reads nothing more after the call, and the changes do not need its value.
LAST_CALLS = [
    "INSERT { :new :p 9 } WHERE { FILTER(COALESCE(:bad(1), true)) }",
    "INSERT { :new :p 9 } WHERE { :b :p ?v BIND(:bad(?v) AS ?t) }",
    "DELETE { :a :p 1 } WHERE { VALUES ?v { 1 } BIND(:bad(?v) AS ?t) }",
    "INSERT { :new :p 9 } WHERE { BIND(:bad(1) AS ?t) } ; INSERT DATA { :z :p 3 }",
]


@pytest.mark.parametrize("text", LAST_CALLS)
@pytest.mark.parametrize("factory", [Graph, StoreDataset, Store])
def test_an_update_whose_last_call_fails_changes_nothing(factory, text):
    register("bad", raising(ValueError("mine")))
    source = graph(factory)
    with pytest.raises(ValueError, match="mine"):
        source.update(PREFIX + text)
    assert len(source) == 2
    source.update(PREFIX + "INSERT DATA { :z :p 3 }")
    assert len(source) == 3


@pytest.mark.parametrize(
    "text",
    [*LAST_CALLS, "SELECT (:bad(1) AS ?t) {}", "SELECT ?t { ?x :p ?v BIND(:bad(?v) AS ?t) }"],
)
def test_a_failing_function_ends_the_transaction_also_if_the_error_is_caught(text):
    register("bad", raising(ValueError("mine")))
    source = graph()

    def run():
        with source.transaction() as transaction:
            call = transaction.query if text.startswith("SELECT") else transaction.update
            with pytest.raises(ValueError, match="mine"):
                call(PREFIX + text)
            transaction.add((URIRef("urn:f:z"), URIRef("urn:f:p"), Literal(3)))

    assert isinstance(within_time(run), RuntimeError)
    assert len(source) == 2


@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_functions_work_in_a_transaction_on_the_thread_of_the_caller(factory):
    threads = set()

    def twice(value):
        threads.add(threading.get_ident())
        return Literal(int(value) * 2)

    register("twice", twice)

    def run():
        source = graph(factory)
        with source.transaction() as transaction:
            transaction.update(
                PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:twice(?v) AS ?t) }"
            )
            rows = answers(transaction, "SELECT ?x { ?x :q ?v FILTER(:twice(?v) = 8) }")
            text = PREFIX + "SELECT ?x { ?x :q ?v FILTER(:twice(?v) = 8) }"
            assert answers(transaction, prepareQuery(text)) == rows
        return rows, len(source), {threading.get_ident()}

    assert within_time(run) == ([(URIRef("urn:f:b"),)], 4, threads)


def test_an_exception_in_a_transaction_reaches_the_caller():
    register("bad", raising(ValueError("mine")))
    source = graph()

    def run():
        with source.transaction() as transaction:
            transaction.add((URIRef("urn:f:z"), URIRef("urn:f:p"), Literal(3)))
            answers(transaction, "SELECT (:bad(1) AS ?t) {}")

    error = within_time(run)
    assert type(error) is ValueError and str(error) == "mine"
    assert len(source) == 2


# Threads and the same graph


@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_a_function_can_query_the_graph_of_the_query(factory):
    source = graph(factory)
    register("size", lambda value: Literal(len(source.query("SELECT * { ?s ?p ?o }"))))
    text = "SELECT ?t { ?x :p ?v BIND(:size(?v) AS ?t) }"
    assert within_time(lambda: answers(source, text)) == [(Literal(2),)] * 2


def test_a_function_can_change_the_graph_of_the_query():
    source = graph()
    register("note", lambda value: source.add((value, URIRef("urn:f:n"), value)) and None)
    within_time(lambda: answers(source, "SELECT ?t { ?x :p ?v BIND(:note(?x) AS ?t) }"))
    assert len(source) == 4


def test_a_function_in_an_update_reads_the_state_before_it_and_cannot_write():
    source = graph()
    text = PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:inner(?v) AS ?t) }"
    register("inner", lambda value: Literal(len(source)))
    within_time(lambda: source.update(text))
    assert set(source.objects(None, URIRef("urn:f:q"))) == {Literal(2)}
    register("inner", lambda value: source.add((value, value, value)) and value)
    error = within_time(lambda: source.update(text))
    assert isinstance(error, RuntimeError) and "active transaction" in str(error)
    assert len(source) == 4


@pytest.mark.parametrize("use", [len, list, lambda inner: inner.query("ASK { ?s ?p ?o }")])
def test_a_function_that_uses_its_own_transaction_gives_an_error(use):
    source = graph()

    def run():
        with source.transaction() as transaction:
            register("inner", lambda value: Literal(str(use(transaction))))
            answers(transaction, "SELECT (:inner(1) AS ?t) {}")

    error = within_time(run)
    assert isinstance(error, RuntimeError)
    assert "cannot use the transaction that calls it" in str(error)


def test_two_threads_can_call_functions_at_the_same_time():
    source = graph()
    both = threading.Barrier(2, timeout=SECONDS)
    register("meet", lambda value: both.wait() is not None and value)
    text = "SELECT ?v { ?x :p ?v FILTER(:meet(?v)) }"
    outcome = [None, None]

    def run(index):
        outcome[index] = answers(source, text)

    threads = [threading.Thread(target=run, args=(index,), daemon=True) for index in (0, 1)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(SECONDS)
    assert outcome == [[(Literal(1),), (Literal(2),)]] * 2


# RDFLib's own engine


def test_a_raw_function_gets_the_expression_and_the_context():
    def first(expression, context):
        return Literal(len(context.ctx.graph) + len(expression.expr))

    register("raw", first, raw=True)
    text = "SELECT ?t { ?x :p ?v BIND(:raw(?v, 1/0) AS ?t) }"
    for factory in (Graph, StoreDataset):
        for query in (text, prepareQuery(PREFIX + text)):
            assert answers(graph(factory), query) == [(Literal(4),)] * 2


def test_a_raw_function_in_an_update_and_a_transaction():
    register("raw", lambda expression, context: Literal("raw"), raw=True)
    update = PREFIX + "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:raw(?v) AS ?t) }"
    source = graph()
    source.update(update)
    assert len(source) == 4
    with source.transaction() as transaction:
        transaction.update(PREFIX + "DELETE WHERE { ?x :q ?t }")
        transaction.update(update)
        assert len(transaction) == 4


def test_the_low_level_store_refuses_a_raw_function():
    register("raw", lambda expression, context: Literal(1), raw=True)
    store = Store().parse(data=DATA)
    for call in (
        lambda: store.query(PREFIX + "SELECT (:raw(1) AS ?t) {}"),
        lambda: store.update(PREFIX + "INSERT { :a :b ?t } WHERE { BIND(:raw(1) AS ?t) }"),
    ):
        with pytest.raises(NotImplementedError, match="urn:f:raw"):
            call()
    assert len(store) == 2
    assert answers(store, "SELECT ?x { ?x :p 1 }") == [(URIRef("urn:f:a"),)]


def test_a_function_that_becomes_raw_during_a_query_gives_an_error():
    register("turn", lambda value: register("turn", lambda e, c: None, raw=True) and value)
    with pytest.raises(NotImplementedError, match="urn:f:turn"):
        answers(graph(), "SELECT (:turn(?v) AS ?t) { ?x :p ?v }")


@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_custom_evals_are_asked(factory):
    parts = []

    def evaluate(context, part):
        parts.append(part.name)
        raise NotImplementedError

    CUSTOM_EVALS["test"] = evaluate
    source = graph(factory)
    assert len(answers(source, "SELECT ?x { ?x :p ?v }")) == 2
    assert "BGP" in parts
    parts.clear()
    source.update(PREFIX + "INSERT { ?x :q ?v } WHERE { ?x :p ?v }")
    assert "BGP" in parts
    assert len(source) == 4


def test_a_failing_raw_function_ends_the_transaction_without_changes():
    register("bad", raising(ValueError("mine")), raw=True)
    source = graph()
    with pytest.raises(ValueError, match="mine"):
        with source.transaction() as transaction:
            transaction.update(
                PREFIX + "INSERT DATA { :z :p 3 } ; "
                "INSERT { ?x :q ?t } WHERE { ?x :p ?v BIND(:bad(?v) AS ?t) }"
            )
    assert len(source) == 2


def test_nothing_is_registered_before_the_engine_of_rdflib_is_loaded(monkeypatch):
    for name in ("rdflib.plugins.sparql", "rdflib.plugins.sparql.operators"):
        monkeypatch.delitem(sys.modules, name)
    _functions._has_evaluation_plugins.cache_clear()
    assert answers(graph(), "SELECT ?x { ?x :p 1 }") == [(URIRef("urn:f:a"),)]


def test_the_entries_of_installed_packages_count_too(monkeypatch):
    parts = []

    def evaluate(context, part):
        parts.append(part.name)
        raise NotImplementedError

    CUSTOM_EVALS["installed"] = evaluate
    monkeypatch.delitem(sys.modules, "rdflib.plugins.sparql")
    monkeypatch.setattr(_functions, "_has_evaluation_plugins", lambda: True)
    assert answers(graph(), "SELECT ?x { ?x :p 1 }") == [(URIRef("urn:f:a"),)]
    assert "BGP" in parts


def test_rdf_12_terms_go_in_and_out_of_a_function():
    seen = []
    register("same", lambda term: seen.append(term) or term)
    source = Graph().parse(
        data='<urn:s> <urn:p> <<( <urn:a> <urn:b> "c"@en--rtl )>>, "d"@en--ltr .', format="turtle"
    )
    rows = answers(source, "SELECT ?t { ?s <urn:p> ?o BIND(:same(?o) AS ?t) }")
    assert {row[0] for row in rows} == set(source.objects()) == set(seen)


@pytest.mark.parametrize("factory", [OriginalGraph, Graph])
def test_a_function_gets_and_gives_language_tags_as_written(factory):
    seen = []
    register("same", lambda value: seen.append(str(value.language)) or value)
    source = factory()
    for number, tag in enumerate(("en-GB", "en-gb", "EN-GB")):
        source.add((URIRef(f"urn:{number}"), RDFS.label, Literal("colour", lang=tag)))
    rows = source.query(PREFIX + "SELECT ?s (:same(?o) AS ?r) { ?s ?p ?o }")
    assert {str(row.s): str(row.r.language) for row in rows} == {
        "urn:0": "en-GB",
        "urn:1": "en-gb",
        "urn:2": "EN-GB",
    }
    assert sorted(seen) == ["EN-GB", "en-GB", "en-gb"]


@pytest.mark.parametrize("factory", [OriginalGraph, Graph])
def test_order_by_puts_equal_texts_in_the_order_of_their_tags(factory):
    source = factory()
    for number, tag in enumerate(("de", "Fr", "es")):
        source.add((URIRef(f"urn:{number}"), RDFS.label, Literal("x", lang=tag)))
    found = [str(row.o.language) for row in source.query("SELECT ?o { ?s ?p ?o } ORDER BY ?o")]
    assert found == (["Fr", "de", "es"] if factory is OriginalGraph else ["de", "es", "Fr"])


@pytest.mark.parametrize(
    ("minus", "inline"),
    [
        ("?y :p ?v { BIND(:next(:c) AS ?y) }", "?y :p ?v { BIND(:a AS ?y) }"),
        (
            "?y :p ?v { BIND(:a AS ?y) } FILTER(:is_a(?v))",
            "?y :p ?v { BIND(:a AS ?y) } FILTER(?v = :a)",
        ),
        # By the standard and in RDFLib the FILTER does not see ?x of the row before OPTIONAL.
        ("?y :p ?v { BIND(:a AS ?y) } FILTER(:is_a(?x))", "?y :p ?v FILTER(false)"),
        ("?y :p ?v FILTER(:is_a(?y))", "?y :p ?v FILTER(?y = :a)"),
    ],
)
def test_a_function_in_minus_gives_the_same_as_its_value(minus, inline):
    a = URIRef("urn:f:a")
    register("next", lambda node: a)
    register("is_a", lambda node: Literal(node == a))
    data = "@prefix : <urn:f:> . :a :p :a . :a :p :b . :b :p :c . :c :p :a ."
    results = []
    for right in (minus, inline):
        where = f"?y :p ?x OPTIONAL {{ ?v :p ?w MINUS {{ {right} }} BIND(1 AS ?hit) }}"
        dataset = StoreDataset()
        dataset.parse(data=data, format="turtle")
        rows = answers(dataset, f"SELECT * {{ {where} }}")
        dataset.update(f"{PREFIX} DELETE {{ ?v :p ?w }} WHERE {{ {where} }}")
        results.append((rows, sorted(dataset.quads())))
    assert results[0] == results[1]
