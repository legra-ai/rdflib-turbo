"""SPARQL and SHACL compare values as the SPARQL operator table (section 17.3) says."""

import random

import pytest
from pyshacl_turbo import validate
from rdflib import Graph as ReferenceGraph
from rdflib import Literal
from rdflib.namespace import XSD
from rdflib_turbo import Graph

XSD_PREFIX = "http://www.w3.org/2001/XMLSchema#"
PREFIXES = f"PREFIX xsd: <{XSD_PREFIX}> PREFIX sh: <http://www.w3.org/ns/shacl#> "
SMALLER_AND_LARGER = [
    ("false", "true"),
    ('"0"^^xsd:boolean', "true"),
    ("1", "1.5"),
    ("1.1", '"1.5"^^xsd:float'),
    ('"1"^^xsd:byte', "1.5e0"),
    ('"1"^^xsd:unsignedLong', '"2"^^xsd:short'),
    ('"a"', '"b"^^xsd:string'),
    ('"2020-01-01T00:00:00Z"^^xsd:dateTime', '"2020-01-01T00:00:00-01:00"^^xsd:dateTime'),
    ('"2020-01-01"^^xsd:date', '"2021-01-01"^^xsd:date'),
    ('"01:00:00"^^xsd:time', '"02:00:00"^^xsd:time'),
    ('"PT1H"^^xsd:dayTimeDuration', '"P1D"^^xsd:dayTimeDuration'),
    ('"P1M"^^xsd:yearMonthDuration', '"P1Y"^^xsd:yearMonthDuration'),
]


def _typed(text, datatype):
    return f'"{text}"^^<{XSD_PREFIX}{datatype}>'


def values(query, data=""):
    graph = Graph().parse(data=PREFIXES + data, format="turtle")
    return [None if row[0] is None else str(row[0]) for row in graph.query(PREFIXES + query)]


@pytest.mark.parametrize(("smaller", "larger"), SMALLER_AND_LARGER)
def test_filters_find_the_smaller_and_the_larger_value(smaller, larger):
    data = f"<urn:smaller> <urn:p> {smaller} . <urn:larger> <urn:p> {larger} ."

    def found(condition):
        query = f"SELECT ?s {{ ?s <urn:p> ?v FILTER(?v {condition}) }}"
        return {name.removeprefix("urn:") for name in values(query, data)}

    assert found(f"< {larger}") == {"smaller"}
    assert found(f"<= {larger}") == {"smaller", "larger"}
    assert found(f"> {smaller}") == {"larger"}
    assert found(f">= {smaller}") == {"smaller", "larger"}
    assert found(f"< {smaller}") == found(f"> {larger}") == set()


def test_an_expression_can_compare_booleans():
    assert values("SELECT (true > false AS ?v) {}") == ["true"]
    assert values("SELECT (IF(false < true, 'yes', 'no') AS ?v) {}") == ["yes"]
    assert values("SELECT ?v { BIND((1 = 1) <= (1 = 2) AS ?v) }") == ["false"]


def test_nan_is_a_number_that_is_not_smaller_or_larger():
    data = '<urn:s> <urn:p> 1.5, "NaN"^^xsd:double .'
    assert values("SELECT ?v { ?s ?p ?v FILTER(?v < 5) }", data) == ["1.5"]
    assert values("SELECT ?v { ?s ?p ?v FILTER(!(?v < 5)) }", data) == ["NaN"]


def test_order_by_accepts_any_mix_of_types():
    """The sort panicked when numbers and numeric strings were mixed."""
    numbers = [str(number) for number in range(1, 40)]
    strings = sorted(numbers)
    expected = ["false", "true", *numbers, *strings]
    mixed = ["false", "true", *numbers, *(f'"{text}"' for text in strings)]
    for seed in range(20):
        random.Random(seed).shuffle(mixed)
        rows = f"VALUES ?x {{ {' '.join(mixed)} }}"
        assert values(f"SELECT ?x {{ {rows} }} ORDER BY ?x") == expected
        assert values(f"SELECT ?x {{ {rows} }} ORDER BY DESC(?x)") == expected[::-1]
        assert values(f"SELECT (MIN(?x) AS ?v) {{ {rows} }}") == ["false"]
        assert values(f"SELECT (MAX(?x) AS ?v) {{ {rows} }}") == ["9"]


def test_types_follow_each_other_by_datatype():
    """RDFLib's order, with all numbers in the place of xsd:integer."""
    ordered = [
        "<urn:x>",
        '"a"^^<http://a/type>',
        '"http://a"^^xsd:anyURI',
        "false",
        '"2020-01-01"^^xsd:date',
        '"2020-01-01T00:00:00"^^xsd:dateTime',
        '"PT36H"^^xsd:dayTimeDuration',
        '"P1Y2M3D"^^xsd:duration',
        '"2020"^^xsd:gYear',
        "1.5",
        "2",
        "3.5e0",
        '"x"^^xsd:integer',
        '"a"',
        '"04:05:06"^^xsd:time',
        '"a"^^xsd:token',
        '"P1Y2M"^^xsd:yearMonthDuration',
        '"a"^^<urn:t>',
    ]
    expected = [term.split('"')[1] if '"' in term else term.strip("<>") for term in ordered]
    expected[expected.index("3.5e0")] = "3.5"
    for seed in range(5):
        random.Random(seed).shuffle(ordered)
        rows = f"VALUES ?x {{ {' '.join(ordered)} }}"
        found = values(f"SELECT ?x {{ {rows} }} ORDER BY ?x")
        assert [text.replace("3.5e0", "3.5") for text in found] == expected
        assert values(f"SELECT (MIN(?x) AS ?v) {{ {rows} FILTER(!isIRI(?x)) }}") == ["a"]
        assert values(f"SELECT (MAX(?x) AS ?v) {{ {rows} }}") == ["a"]


@pytest.mark.parametrize(
    ("constraint", "expected"),
    [
        ("sh:minInclusive false", set()),
        ("sh:minInclusive true", {False}),
        ("sh:minExclusive false", {False}),
        ("sh:minExclusive true", {False, True}),
        ("sh:maxInclusive false", {True}),
        ("sh:maxInclusive true", set()),
        ("sh:maxExclusive false", {False, True}),
        ("sh:maxExclusive true", {True}),
        ("sh:lessThan <urn:true>", {True}),
        ("sh:lessThanOrEquals <urn:true>", set()),
        ("sh:lessThan <urn:false>", {False, True}),
        ("sh:lessThanOrEquals <urn:false>", {True}),
        (
            'sh:sparql [ sh:select "SELECT $this ?value { $this $PATH ?value'
            ' FILTER(?value > false) }" ]',
            {True},
        ),
    ],
)
def test_shapes_compare_booleans(constraint, expected):
    data = "<urn:s> <urn:p> true, false ; <urn:true> true ; <urn:false> false ."
    shapes = (
        "<urn:S> a sh:NodeShape ; sh:targetNode <urn:s> ;"
        f" sh:property [ sh:path <urn:p> ; {constraint} ] ."
    )
    conforms, report, _ = validate(
        ReferenceGraph().parse(data=data, format="turtle"),
        shacl_graph=ReferenceGraph().parse(data=PREFIXES + shapes, format="turtle"),
    )
    found = set(report.objects(None, ReferenceGraph().namespace_manager.expand_curie("sh:value")))
    assert found == {Literal(value, datatype=XSD.boolean) for value in expected}
    assert conforms is not bool(expected)


@pytest.mark.parametrize("name", ["start", "s", "from", "x", "a", "begin"])
@pytest.mark.parametrize("length", ["length", "d", "m", "y", None])
@pytest.mark.parametrize(
    "start,end,duration",
    [
        ("2020-01-31", "2020-03-31", _typed("P1M", "yearMonthDuration")),
        ("2020-01-31T10:00:00Z", "2020-01-31T12:00:00Z", _typed("PT1H", "dayTimeDuration")),
        ("2020-01-31T10:00:00", "2020-02-02T10:00:00", _typed("P1D", "dayTimeDuration")),
    ],
)
def test_a_duration_added_to_a_date_is_found_whatever_the_names(start, end, duration, name, length):
    # The engine once sorted the operands of + by the hash of the names of the variables.
    datatype = "dateTime" if "T" in start else "date"
    data = (
        f"<urn:a> <urn:start> {_typed(start, datatype)} ; <urn:end> {_typed(end, datatype)} ; "
        f"<urn:length> {duration} ."
    )
    pattern = f"$this <urn:start> ?{name} ; <urn:end> ?end . "
    pattern += f"$this <urn:length> ?{length} . " if length else ""
    condition = f"?end > ?{name} + {f'?{length}' if length else duration}"
    shapes = (
        "<urn:shape> a sh:NodeShape ; sh:targetNode <urn:a> ; sh:sparql [ sh:select "
        f"'''SELECT $this WHERE {{ {pattern} FILTER({condition}) }}''' ] ."
    )
    conforms, _, text = validate(
        ReferenceGraph().parse(data=PREFIXES + data, format="turtle"),
        shacl_graph=ReferenceGraph().parse(data=PREFIXES + shapes, format="turtle"),
    )
    assert not conforms, text
