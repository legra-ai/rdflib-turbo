"""Functions registered with RDFLib are called by the SPARQL of SHACL shapes, as in pySHACL."""

import sys
import threading
import warnings

import pyshacl
import pyshacl.graph_abstraction
import pyshacl_turbo
import pyshacl_turbo.graph_abstraction
import pytest
from rdflib import SH, XSD, Literal, URIRef
from rdflib import Graph as OriginalGraph
from rdflib.plugins.sparql import operators
from rdflib.plugins.sparql.operators import register_custom_function, unregister_custom_function
from rdflib.plugins.sparql.sparql import SPARQLError
from rdflib_turbo import (
    Graph,
    RegisteredFunctionWarning,
    StoreDataset,
    UnknownFunctionWarning,
    _functions,
)
from rdflib_turbo._native import NativeDataset, SharedShapes
from rdflib_turbo._native import shacl as _native_shacl

PREFIXES = """
@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
"""
DATA = PREFIXES + ":a a :C ; :v 1 ."
F = URIRef("http://e/f")
SECONDS = 20

FILTER = 'sh:sparql [ sh:select "SELECT $this { FILTER(<http://e/f>($this)) }" ]'
SHAPE = ":S a sh:NodeShape ; sh:targetClass :C ; "
CONSTRAINT = f"{SHAPE} {FILTER} ."
NAMED = f":N a sh:NodeShape ; {FILTER} . "
MISSING = "sh:property [ sh:path :none ; sh:minCount 1 ] ."
MADE = ":G a sh:NodeShape ; sh:targetNode :g ; sh:property [ sh:path :made ; sh:maxCount 0 ] ."
DECLARED = """
:h a sh:SPARQLFunction ; sh:parameter [ sh:path :x ] ; sh:returnType xsd:boolean ;
    sh:ask "ASK { FILTER(<http://e/f>($x)) }" . """
SHAPES = {
    "filter": CONSTRAINT,
    "bind": f'{SHAPE} sh:sparql [ sh:select "SELECT $this ?value {{ BIND(<http://e/f>($this) AS ?value) }}" ] .',
    "property": f"""{SHAPE} sh:property [ sh:path :v ; sh:sparql [ sh:select
        "SELECT $this ?value {{ $this $PATH ?value FILTER(<http://e/f>(?value)) }}" ] ] .""",
    "ask validator": f"""{SHAPE} :q 1 . :K a sh:ConstraintComponent ; sh:parameter [ sh:path :q ] ;
        sh:validator [ a sh:SPARQLAskValidator ; sh:ask "ASK {{ FILTER(!<http://e/f>($value)) }}" ] .""",
    "select validator": f"""{SHAPE} :q 1 . :K a sh:ConstraintComponent ; sh:parameter [ sh:path :q ] ;
        sh:nodeValidator [ a sh:SPARQLSelectValidator ;
            sh:select "SELECT $this {{ FILTER(<http://e/f>($this)) }}" ] .""",
    "target": f""":S a sh:NodeShape ; sh:target [ a sh:SPARQLTarget ;
        sh:select "SELECT ?this {{ ?this a <http://e/C> FILTER(<http://e/f>(?this)) }}" ] ; {MISSING}""",
    "target type": f""":T a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
        sh:parameter [ sh:path :k ] ;
        sh:select "SELECT ?this {{ ?this a $k FILTER(<http://e/f>(?this)) }}" .
        :S a sh:NodeShape ; sh:target [ a :T ; :k :C ] ; {MISSING}""",
    "rule": f"""{SHAPE} sh:rule [ a sh:SPARQLRule ; sh:construct
        "CONSTRUCT {{ <http://e/g> <http://e/made> ?v }} {{ BIND(<http://e/f>($this) AS ?v) }}" ] .
        {MADE}""",
    "condition": f"""{NAMED} {SHAPE} sh:rule [ a sh:TripleRule ; sh:condition :N ;
        sh:subject :g ; sh:predicate :made ; sh:object 1 ] . {MADE}""",
    "declared function": f"""{DECLARED} {SHAPE}
        sh:sparql [ sh:select "SELECT $this {{ FILTER(<http://e/h>($this)) }}" ] .""",
    "expression": f"{DECLARED} {SHAPE} sh:expression [ :h ( sh:this ) ] .",
}


@pytest.fixture(autouse=True)
def restored_table():
    before = dict(operators._CUSTOM_FUNCTIONS)
    yield
    operators._CUSTOM_FUNCTIONS.clear()
    operators._CUSTOM_FUNCTIONS.update(before)


def register(function, name=F, **options):
    register_custom_function(name, function, override=True, **options)


def raising(error):
    def function(*arguments):
        raise error

    return function


FUNCTIONS = {
    "true": lambda value: Literal(True),
    "false": lambda value: Literal(False),
    "none": lambda value: None,
    "term": lambda value: value,
    "SPARQLError": raising(SPARQLError("mine")),
    "TypeError": raising(TypeError("mine")),
    "ValueError": raising(ValueError("mine")),
    "arguments": lambda first, second: first,
}


def outcome(package, data, shapes, **options):
    """Whether the data conforms and the values of the results, or the exception."""
    options = {"advanced": True, **options}
    try:
        conforms, report, _ = package.validate(data, shacl_graph=PREFIXES + shapes, **options)
    except Exception as error:
        return type(error).__name__, str(error)
    return conforms, sorted(o.n3() for o in report.objects(None, SH.value))


def graph(factory=Graph):
    return factory().parse(data=DATA, format="turtle")


def within_time(call):
    """The outcome of a call in a thread, or a failure if it hangs."""
    found = []
    thread = threading.Thread(target=lambda: found.append(call()), daemon=True)
    thread.start()
    thread.join(SECONDS)
    assert found, "the validation hangs"
    return found[0]


@pytest.mark.parametrize("function", FUNCTIONS)
@pytest.mark.parametrize("shape", SHAPES)
def test_every_query_of_a_shape_calls_the_function_as_in_pyshacl(shape, function):
    register(FUNCTIONS[function])
    expected = outcome(pyshacl, graph(OriginalGraph), SHAPES[shape])
    assert expected[0] in (True, False) or function == "ValueError", "pySHACL refuses the shapes"
    for factory in (OriginalGraph, Graph, StoreDataset):
        assert outcome(pyshacl_turbo, graph(factory), SHAPES[shape]) == expected, factory
    assert outcome(pyshacl_turbo, DATA, SHAPES[shape]) == expected


@pytest.mark.parametrize("inference", ["rdfs", "owlrl", "both"])
def test_functions_work_with_inference(inference):
    register(lambda value: Literal(True))
    data = DATA.replace(":a a :C", ":D rdfs:subClassOf :C . :a a :D")
    for given in (data, Graph().parse(data=data, format="turtle")):
        assert outcome(pyshacl_turbo, given, CONSTRAINT, inference=inference) == (
            False,
            ["<http://e/a>"],
        )


@pytest.mark.parametrize("advanced", [False, True])
def test_a_constraint_needs_no_advanced_features(advanced):
    register(lambda value: Literal(True))
    assert outcome(pyshacl_turbo, DATA, CONSTRAINT, advanced=advanced)[0] is False


def test_a_shape_that_a_filter_uses_calls_the_function():
    # pySHACL cannot run SPARQL in such a shape.
    shapes = (
        f"{NAMED} {SHAPE} sh:expression [ sh:exists [ sh:filterShape :N ; sh:nodes sh:this ] ] ."
    )
    for value in (True, False):
        register(lambda _, value=value: Literal(value))
        assert outcome(pyshacl_turbo, DATA, shapes)[0] is not value


def test_an_expression_cannot_name_a_registered_function():
    register(lambda value: Literal(True))
    shapes = f"{SHAPE} sh:expression [ :f ( sh:this ) ] ."
    expected = outcome(pyshacl, graph(OriginalGraph), shapes)
    assert expected[0] == "ReportableRuntimeError" and str(F) in expected[1]
    assert outcome(pyshacl_turbo, DATA, shapes) == expected


def test_a_function_of_the_shapes_graph_comes_first_and_the_registered_one_stays():
    register(function := FUNCTIONS["true"])
    shapes = (
        ":f a sh:SPARQLFunction ; sh:parameter [ sh:path :x ] ; sh:returnType xsd:boolean ; "
        'sh:ask "ASK { FILTER(false) }" . ' + CONSTRAINT
    )
    assert outcome(pyshacl_turbo, DATA, shapes) == (True, [])
    assert operators._CUSTOM_FUNCTIONS[F] == (function, False)
    # Without advanced features the shapes graph declares no functions.
    assert outcome(pyshacl_turbo, DATA, shapes, advanced=False)[0] is False


def test_a_python_value_counts_and_gives_one_warning():
    _functions._warned.clear()
    register(lambda value: True)
    with pytest.warns(RegisteredFunctionWarning, match="returned the Python type bool") as caught:
        assert outcome(pyshacl_turbo, DATA, CONSTRAINT)[0] is False
        assert outcome(pyshacl_turbo, DATA, CONSTRAINT)[0] is False
    assert len([w for w in caught if w.category is RegisteredFunctionWarning]) == 1


def test_a_returned_argument_stays_as_it_is():
    register(lambda value: value)
    data = PREFIXES + ':a a :C ; :v "01"^^xsd:integer, "True"^^xsd:boolean .'
    query = "SELECT $this ?value { $this <http://e/v> ?v BIND(<http://e/f>(?v) AS ?value) }"
    shapes = f'{SHAPE} sh:sparql [ sh:select "{query}" ] .'
    values = [f'"01"^^<{XSD.integer}>', f'"True"^^<{XSD.boolean}>']
    assert outcome(pyshacl_turbo, data, shapes) == (False, values)


def test_a_lost_error_of_pyshacl_reaches_the_caller():
    # RDFLib loses a KeyError inside another expression: pySHACL then reports a violation.
    register(raising(KeyError("mine")))
    assert outcome(pyshacl, graph(OriginalGraph), SHAPES["ask validator"])[0] is False
    assert outcome(pyshacl_turbo, DATA, SHAPES["ask validator"]) == ("KeyError", "'mine'")


def test_a_raw_function_is_an_error_only_if_a_shape_calls_it():
    register(lambda expression, context: Literal(True), raw=True)
    register(lambda expression, context: Literal(True), URIRef("http://e/other"), raw=True)
    for data in (DATA, graph()):
        kind, message = outcome(pyshacl_turbo, data, CONSTRAINT)
        assert kind == "NotImplementedError"
        assert "cannot call <http://e/f>, which is registered with raw=True" in message
    assert outcome(pyshacl_turbo, DATA, CONSTRAINT.replace("http://e/f", "http://e/absent")) == (
        True,
        [],
    )


def test_a_replaced_cast_is_called_and_a_removed_one_is_an_error():
    shapes = f'{SHAPE} sh:sparql [ sh:select "SELECT $this {{ FILTER(xsd:boolean(1)) }}" ] .'
    assert outcome(pyshacl_turbo, DATA, shapes)[0] is False
    register(lambda value: Literal(False), XSD.boolean)
    assert outcome(pyshacl_turbo, DATA, shapes)[0] is True
    del operators._CUSTOM_FUNCTIONS[XSD.boolean]
    assert outcome(pyshacl_turbo, DATA, shapes)[0] is True


@pytest.mark.parametrize("factory", [lambda: DATA, graph])
def test_compiled_shapes_follow_the_registration(factory):
    program = pyshacl_turbo.CompiledShapes(PREFIXES + CONSTRAINT, advanced=True)

    def conforms():
        return program.validate(factory())[0]

    assert conforms()
    register(yes := FUNCTIONS["true"])
    assert not conforms()
    register(FUNCTIONS["false"])
    assert conforms()
    register(yes)
    assert not conforms()
    unregister_custom_function(F, yes)
    assert conforms()


def test_shapes_without_such_a_function_never_look_one_up(monkeypatch):
    register(FUNCTIONS["true"])
    monkeypatch.setattr(_functions, "called_in_shapes", lambda names: pytest.fail("looked up"))
    shapes = (
        f"{SHAPE} sh:sparql [ sh:select \"SELECT $this {{ FILTER(REGEX(STR($this), 'a')) }}\" ] ."
    )
    for data in (DATA, graph()):
        assert outcome(pyshacl_turbo, data, shapes)[0] is False


# The graph, threads and transactions


@pytest.mark.parametrize("inplace", [False, True])
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
@pytest.mark.parametrize("shape", ["filter", "target", "rule"])
def test_a_function_can_read_the_graph(shape, factory, inplace):
    data = graph(factory)
    register(lambda value: Literal(data.query("ASK { ?x a <http://e/C> }").askAnswer))
    result = within_time(lambda: outcome(pyshacl_turbo, data, SHAPES[shape], inplace=inplace))
    assert result[0] is False


@pytest.mark.parametrize("shape", SHAPES)
def test_functions_run_on_the_thread_of_the_caller_in_a_transaction(shape):
    threads = set()
    register(lambda value: threads.add(threading.get_ident()) or Literal(True))

    def run():
        with graph().transaction() as transaction:
            result = outcome(pyshacl_turbo, transaction, SHAPES[shape], inplace=True)
        return result, {threading.get_ident()}

    result, caller = within_time(run)
    register(FUNCTIONS["true"])
    assert result == outcome(pyshacl, graph(OriginalGraph), SHAPES[shape])
    assert threads == caller


def test_a_function_that_uses_its_own_transaction_gives_an_error():
    def run():
        with graph().transaction() as transaction:
            register(lambda value: Literal(len(transaction)))
            return outcome(pyshacl_turbo, transaction, CONSTRAINT)

    def guarded():
        try:
            return run()
        except RuntimeError as error:
            return error

    # The validation gives the error, or the transaction that it ended does.
    assert "transaction" in str(within_time(guarded))


@pytest.mark.parametrize("inplace", [False, True])
def test_a_rule_whose_function_fails_changes_nothing(inplace):
    register(raising(ValueError("mine")))
    data = graph()
    assert outcome(pyshacl_turbo, data, SHAPES["rule"], inplace=inplace) == ("ValueError", "mine")
    assert len(data) == 2
    data.add((F, F, F))
    assert len(data) == 3


@pytest.mark.parametrize("inplace", [False, True])
def test_a_function_can_read_a_native_dataset_while_its_rules_run(inplace):
    data = NativeDataset()
    data.load(DATA, "turtle", None, True)
    sizes = []
    register(lambda value: sizes.append(len(data)) or Literal(True))
    program = SharedShapes(
        PREFIXES + SHAPES["rule"],
        True,
        [],
        _policy=_native_shacl._REGEX_POLICY,
        _comparison_policy=_native_shacl._VALUE_COMPARISON_POLICY,
    )
    assert within_time(lambda: program.validate(data, "{}", inplace))[0] is False
    within_time(lambda: program.expand(data, "{}", inplace))
    assert set(sizes) <= {2, 3} and len(sizes) >= 2


def test_threads_share_a_dataset_that_their_functions_read():
    """Nobody holds a lock of the store, or Python, while waiting for the other one."""
    data = StoreDataset()
    data.parse(data=DATA, format="turtle")
    query = "SELECT ?x { ?x a <http://e/C> FILTER(<http://e/f>(?x)) }"
    update = "INSERT { ?x <http://e/n> 2 } WHERE { ?x a <http://e/C> FILTER(<http://e/f>(?x)) }"
    register(lambda value: Literal(len(data) + len(list(data.query("SELECT * { ?s ?p ?o }"))) > 0))
    uses = [
        lambda: len(data.query(query)) == 1,
        # A FILTER that is true finds the node, so the data doesn't conform.
        lambda: not pyshacl_turbo.validate(data, shacl_graph=PREFIXES + CONSTRAINT)[0],
        lambda: len(data.serialize(format="nquads").splitlines()) >= 2,
    ]
    found = []

    def work(number):
        for _ in range(20):
            if number:
                found.append(uses[number % len(uses)]())
            else:
                # One writer: a second one at the same moment gets an error.
                data.update(update)
                data.parse(data=f"<urn:s> <urn:p> {len(found)} .", format="turtle")

    def run():
        threads = [
            threading.Thread(target=work, args=(number,), daemon=True) for number in range(8)
        ]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()

    within_time(run)
    assert found == [True] * 140


# Questions about targets, and rules without a validation


def test_rules_without_a_validation_call_the_function():
    register(lambda value: Literal("made"))
    for data in (graph(OriginalGraph), graph()):
        result = pyshacl_turbo.shacl_rules(
            data, shacl_graph=PREFIXES + SHAPES["rule"], advanced=True
        )
        assert Literal("made") in {value for *_, value in result.triples((None, None, None))}


# Facts about literals, which rules give and which are not RDF

LITERALS = PREFIXES + ':a :p "x", :b .'
SAYS_KNOWN = """:R a sh:NodeShape ; sh:order 1 ; sh:targetObjectsOf :p ; sh:rule [
    a sh:TripleRule ; sh:subject sh:this ; sh:predicate rdf:type ; sh:object :Known ] . """
ON_KNOWN = {
    "constraint": """:S a sh:NodeShape ; sh:targetClass :Known ;
        sh:sparql [ sh:select "SELECT $this { FILTER(CONDITION) }" ] .""",
    "later rule": f""":S a sh:NodeShape ; sh:order 2 ; sh:targetClass :Known ;
        sh:rule [ a sh:SPARQLRule ; sh:construct
            "CONSTRUCT {{ <http://e/g> <http://e/made> $this }} {{ FILTER(CONDITION) }}" ] . {MADE}""",
}


@pytest.mark.parametrize("shape", ON_KNOWN)
def test_a_literal_of_such_a_fact_is_an_ordinary_argument(shape, caplog):
    """The function gets terms only, so nothing warns that it doesn't see the fact."""
    rdf = "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> . "
    shapes = rdf + SAYS_KNOWN + ON_KNOWN[shape]

    def run(package, condition):
        caplog.clear()
        found = outcome(package, LITERALS, shapes.replace("CONDITION", condition))
        return found, [r.getMessage() for r in caplog.records if r.name == "rdflib_turbo.shacl"]

    called = []
    register(lambda value: called.append(value) or Literal(isinstance(value, Literal)))
    expected, _ = run(pyshacl, "<http://e/f>($this)")
    assert expected[0] is False and Literal("x") in called
    called.clear()
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        found, log = run(pyshacl_turbo, "<http://e/f>($this)")
    assert found == expected
    assert Literal("x") in called
    assert log == run(pyshacl_turbo, "isLiteral($this)")[1]


# Functions that SPARQL does not know

EXPRESSION = ":E a sh:NodeShape ; sh:targetClass :C ; sh:expression [ :f ( sh:this ) ] ."


@pytest.fixture
def no_name_known(monkeypatch):
    monkeypatch.setattr(_functions, "_unknown", set())


@pytest.mark.parametrize("other", ["", EXPRESSION], ids=["query", "query-and-expression"])
@pytest.mark.parametrize("package", [pyshacl, pyshacl_turbo], ids=["pyshacl", "turbo"])
def test_a_function_for_expressions_is_unknown_in_sparql(no_name_known, other, package):
    """pySHACL's changelog for 0.13.0: a SHACLFunction can be used in rules and node
    expressions, and only a SPARQLFunction in SPARQL.
    """
    calls = []
    shapes = OriginalGraph().parse(data=PREFIXES + CONSTRAINT + other, format="turtle")
    # pySHACL's validate() takes no ShapesGraph.
    validator = package.Validator(
        package.graph_abstraction.DataGraph.from_rdflib(graph(OriginalGraph)),
        shacl_graph=shapes,
        options={"advanced": True},
    )
    known = lambda *terms: calls.append(terms) or Literal(True)  # noqa: E731
    validator.shacl_graph.add_shacl_function(F, known, (False,))
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        conforms, _, _ = validator.run()
    assert conforms
    assert len(calls) == (1 if other else 0)


def test_a_warning_names_an_unknown_function_once(no_name_known):
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        for _ in range(2):
            assert outcome(pyshacl_turbo, DATA, CONSTRAINT)[0] is True
    unknown = [warning for warning in caught if warning.category is UnknownFunctionWarning]
    assert len(unknown) == 1
    assert "<http://e/f>" in str(unknown[0].message)
    assert unknown[0].filename == __file__


CASTS = "string dateTime float double decimal integer boolean date time duration gYear gMonthDay"


@pytest.mark.parametrize(
    "function",
    [
        *(f"<{XSD[name]}>" for name in CASTS.split()),
        "<http://e/h>",
        "STR",
        "<http://e/f>",
    ],
)
def test_no_warning_for_a_function_that_exists(no_name_known, function):
    register(lambda value: Literal(True))
    query = f"SELECT $this {{ FILTER(BOUND(?none) && {function}($this)) }}"
    with warnings.catch_warnings():
        warnings.simplefilter("error", UnknownFunctionWarning)
        result = outcome(
            pyshacl_turbo, DATA, f'{DECLARED} {SHAPE} sh:sparql [ sh:select "{query}" ] .'
        )
    assert result[0] is True


def test_the_javascript_of_the_shapes_is_no_unknown_function(no_name_known):
    with warnings.catch_warnings():
        warnings.simplefilter("error", UnknownFunctionWarning)
        assert outcome(pyshacl_turbo, DATA, f":f a sh:JSFunction . {CONSTRAINT}")[0] is True


def test_the_warning_works_before_rdflib_has_its_engine(no_name_known, monkeypatch):
    monkeypatch.delitem(sys.modules, "rdflib.plugins.sparql.operators")
    with pytest.warns(UnknownFunctionWarning):
        assert (
            _functions.called_in_shapes([("http://e/f", False), (str(XSD.integer), False)]) is None
        )
