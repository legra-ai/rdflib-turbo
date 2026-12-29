"""What the value means that a function in JavaScript or Python gives back."""

import importlib.util

import pyshacl
import pyshacl_turbo
import pytest
from owlrl.DatatypeHandling import use_RDFLib_lexical_conversions
from rdflib import XSD, Graph, Literal, Namespace, term

SH = Namespace("http://www.w3.org/ns/shacl#")
PREFIXES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix ex: <http://example.org/> .
"""
F = "<http://example.org/f>"
HAS_ENGINE = importlib.util.find_spec("pyduktape2") is not None
needs_javascript = pytest.mark.skipif(not HAS_ENGINE, reason="pyduktape2 is not installed")


@pytest.fixture(autouse=True)
def rdflib_reads_literals_as_usual():
    """An inference of owlrl that stops with an error leaves other rules for literals behind.

    They hold in the whole process. With those pySHACL takes 1e-07 and inf for no numbers, so its answers here would depend on
    the tests that ran before.
    """
    saved = dict(term._toPythonMapping)
    use_RDFLib_lexical_conversions()
    yield
    term._toPythonMapping.clear()
    term._toPythonMapping.update(saved)


def components(package, shapes, **options):
    data = Graph().parse(data=PREFIXES + "ex:a ex:p 1 .", format="turtle")
    _, report, _ = package.validate(data, shacl_graph=shapes, advanced=True, **options)
    return sorted(
        str(c).rsplit("#")[-1].replace("ConstraintComponent", "")
        for c in report.objects(None, SH.sourceConstraintComponent)
    ), sorted(report.objects(None, SH.value))


def javascript(returned, datatype, shape, tmp_path):
    file = tmp_path / "library.js"
    file.write_text(f"function f($x) {{ return {returned}; }}")
    declared = f"sh:returnType xsd:{datatype} ;" if datatype else ""
    text = f"""{PREFIXES}
        ex:f a sh:JSFunction ; {declared} sh:parameter [ sh:path ex:x ] ; sh:jsFunctionName "f" ;
            sh:jsLibrary [ sh:jsLibraryURL "{file.as_uri()}"^^xsd:anyURI ] .
        ex:S a sh:NodeShape ; {shape} ."""
    return Graph().parse(data=text, format="turtle")


def constraint(condition):
    return (
        "sh:targetNode ex:a ; "
        f'sh:sparql [ sh:select "SELECT $this WHERE {{ $this ?p ?o FILTER ({condition}) }}" ]'
    )


CALL = f"{F}(?o)"


@needs_javascript
@pytest.mark.parametrize(
    ("returned", "datatype", "condition", "found"),
    [
        ("true", "boolean", CALL, True),
        ("true", "boolean", f"!{CALL}", False),
        ("true", "boolean", f"{CALL} = true", True),
        ("false", "boolean", CALL, False),
        ("false", "boolean", f"!{CALL}", True),
        ("false", "boolean", f"{CALL} = false", True),
        ("true", None, CALL, True),
        ("1e-7", "decimal", CALL, True),
        ("1e-7", "decimal", f"{CALL} < 1", True),
        ("1e-7", None, f"{CALL} < 1", True),
        ("1e16", "double", f"{CALL} > 5", True),
        ("1/0", "double", f"{CALL} > 5", True),
        ("5", "integer", f"{CALL} = 5", True),
        ('"True"', "string", f"{CALL} = 'True'", True),
    ],
)
def test_a_filter_uses_what_the_function_returns(returned, datatype, condition, found, tmp_path):
    shapes = javascript(returned, datatype, constraint(condition), tmp_path)
    expected = ["SPARQL"] if found else []
    assert components(pyshacl, shapes, js=True)[0] == expected
    assert components(pyshacl_turbo, shapes, js=True)[0] == expected


@needs_javascript
@pytest.mark.parametrize("datatype", ["decimal", None])
@pytest.mark.parametrize("returned", ["1/0", "-1/0", "0/0"])
def test_an_infinite_number_or_nan_is_no_decimal(returned, datatype, tmp_path):
    """SHACL-JS, section 8.2: "no result". pySHACL takes the value for true."""
    shapes = javascript(returned, datatype, constraint(CALL), tmp_path)
    assert components(pyshacl, shapes, js=True)[0] == ["SPARQL"]
    assert components(pyshacl_turbo, shapes, js=True)[0] == []


TARGET = (
    f'sh:nodeKind sh:Literal ; sh:target [ a sh:SPARQLTarget ; sh:select "SELECT ?this '
    f'WHERE {{ ?this ?p ?o FILTER ({F}(?o)) }}" ]'
)


@needs_javascript
@pytest.mark.parametrize("datatype", ["boolean", None])
@pytest.mark.parametrize(("returned", "expected"), [("true", ["NodeKind"]), ("false", [])])
def test_the_query_of_a_target_calls_the_function(returned, expected, datatype, tmp_path):
    shapes = javascript(returned, datatype, TARGET, tmp_path)
    assert components(pyshacl, shapes, js=True)[0] == expected
    assert components(pyshacl_turbo, shapes, js=True)[0] == expected


@needs_javascript
def test_an_error_of_the_function_in_a_target_stops_validation(tmp_path):
    shapes = javascript("notDefined", "boolean", TARGET, tmp_path)
    for package in (pyshacl, pyshacl_turbo):
        with pytest.raises(Exception, match="notDefined"):
            components(package, shapes, js=True)


EXPRESSION = f"sh:targetNode ex:a ; sh:expression [ {F} ( sh:this ) ]"


@needs_javascript
def test_an_expression_that_returns_true_conforms(tmp_path):
    """SHACL-AF, section 7: a result for each value node "where Eval(v, $expression) returns a
    node set that is not equal to { true }". pySHACL compares "True"^^xsd:boolean with
    "true"^^xsd:boolean, so it always gives a result.
    """
    shapes = javascript("true", "boolean", EXPRESSION, tmp_path)
    assert components(pyshacl, shapes, js=True)[0] == ["Expression"]
    assert components(pyshacl_turbo, shapes, js=True)[0] == []
    shapes = javascript("false", "boolean", EXPRESSION, tmp_path)
    assert components(pyshacl_turbo, shapes, js=True)[0] == ["Expression"]


def python(function, shape):
    text = f"{PREFIXES} ex:S a sh:NodeShape ; {shape} ."
    graph = pyshacl_turbo.ShapesGraph(Graph().parse(data=text, format="turtle"))
    graph.add_shacl_function("http://example.org/f", function, [False])
    return graph


def as_python_writes(value, datatype):
    return Literal(str(value), datatype=datatype, normalize=False)


@pytest.mark.parametrize(("value", "expected"), [(True, []), (False, ["Expression"])])
def test_a_registered_function_may_write_a_boolean_as_python_does(value, expected):
    shapes = python(lambda _data, _x: as_python_writes(value, XSD.boolean), EXPRESSION)
    assert components(pyshacl_turbo, shapes)[0] == expected


RULE = (
    "sh:targetNode ex:a ; sh:rule [ a sh:TripleRule ; sh:subject sh:this ; "
    f"sh:predicate ex:q ; sh:object [ {F} ( [ sh:path ex:p ] ) ] ] ; "
    "sh:property [ sh:path ex:q ; sh:nodeKind sh:IRI ]"
)


@pytest.mark.parametrize(
    ("value", "datatype", "expected", "expected_datatype"),
    [
        (True, XSD.boolean, "true", XSD.boolean),
        (float("inf"), XSD.double, "INF", XSD.double),
        (float("nan"), XSD.float, "NaN", XSD.float),
        (float("-inf"), XSD.double, "-INF", XSD.double),
        (1e-7, XSD.decimal, "0.0000001", XSD.decimal),
        (True, XSD.string, "True", XSD.string),
    ],
)
def test_a_rule_adds_the_value_as_rdf_writes_it(value, datatype, expected, expected_datatype):
    shapes = python(lambda _data, _x: as_python_writes(value, datatype), RULE)
    ((found,),) = [components(pyshacl_turbo, shapes)[1]]
    assert (str(found), found.datatype) == (expected, expected_datatype)


def values_of(function, argument):
    data = Graph()
    subject = Namespace("http://example.org/")
    data.add((subject.a, subject.p, argument))
    _, report, _ = pyshacl_turbo.validate(data, shacl_graph=python(function, RULE), advanced=True)
    return [str(value) for value in report.objects(None, SH.value)]


def test_a_term_of_the_data_stays_as_it_is():
    """RDFLib writes an infinite number as "inf"."""
    infinite = as_python_writes(float("inf"), XSD.double)
    assert values_of(lambda _data, x: x, infinite) == ["inf"]
    assert values_of(lambda _data, x: infinite, Literal(1)) == ["INF"]


@pytest.mark.parametrize(
    ("value", "datatype", "expected"),
    [(True, XSD.boolean, "true"), (1e-7, XSD.decimal, "0.0000001")],
)
def test_a_value_that_equals_the_argument_can_be_read(value, datatype, expected):
    """Nobody can tell whether the function gives back its argument or an equal value."""
    odd = as_python_writes(value, datatype)
    assert values_of(lambda _data, x: x, odd) == [expected]
    assert values_of(lambda _data, x: as_python_writes(value, datatype), odd) == [expected]
