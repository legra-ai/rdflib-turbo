"""The variables that SHACL gives a value, in constraint queries that aggregate.

`$max` and the others have their value after grouping too: in HAVING, in an expression of the
SELECT, in ORDER BY and outside a subquery.
"""

import pyshacl_turbo
import pytest
from rdflib import Graph, Literal, URIRef
from rdflib.namespace import SH

DATA = """@prefix : <http://e/> .
:a a :T ; :p 1, 2, 3 . :b a :T ; :p 1 . :none a :T ."""
SHAPES = """
@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<http://e/> sh:declare [ sh:prefix "" ; sh:namespace "http://e/"^^xsd:anyURI ] .
:S a sh:NodeShape ; sh:targetClass :T .
"""
# What the filter asks besides the count, so that it needs the variable.
CONDITIONS = {
    "$currentShape": "$currentShape = :S",
    "$shapesGraph": "isBlank($shapesGraph) && EXISTS { GRAPH $shapesGraph { :S a ?type } }",
}
GROUPS = ["GROUP BY $this", ""]
FORMS = {
    "having": "SELECT $this WHERE {{ $this :p ?x }} {group} HAVING ({count})",
    "having and returned": (
        "SELECT $this (COUNT(?x) AS ?n) WHERE {{ $this :p ?x }} {group} HAVING ({count})"
    ),
    "filter after a subquery": (
        "SELECT $this WHERE {{ {{ SELECT $this (COUNT(?x) AS ?n) WHERE {{ $this :p ?x }} {group} }}"
        " FILTER ({n}) }}"
    ),
    "aggregate first": (
        "SELECT $this WHERE {{ {{ SELECT (COUNT(?x) AS ?n) $this WHERE {{ $this :p ?x }} {group} }}"
        " FILTER ({n}) }}"
    ),
    "having in a subquery": (
        "SELECT $this WHERE {{ {{ SELECT $this (COUNT(?x) AS ?n) WHERE {{ $this :p ?x }} {group}"
        " HAVING ({count}) }} }}"
    ),
    "two subqueries": (
        "SELECT $this WHERE {{ {{ SELECT $this (MAX(?n) AS ?m) WHERE {{"
        " {{ SELECT $this (COUNT(?x) AS ?n) WHERE {{ $this :p ?x }} {group} }} FILTER ({n}) }}"
        " GROUP BY $this }} }}"
    ),
}


def report(query, *, parameter=None, value="2", component=True):
    prefixes = "sh:prefixes <http://e/> ;"
    if component:
        name = parameter or "unused"
        shapes = f"""{SHAPES} :S :{name} {value} .
            :C a sh:ConstraintComponent ; sh:parameter [ sh:path :{name} ] ;
            sh:nodeValidator [ a sh:SPARQLSelectValidator ; {prefixes} sh:select '''{query}''' ] ."""
    else:
        shapes = f"{SHAPES} :S sh:sparql [ {prefixes} sh:select '''{query}''' ] ."
    _, graph, text = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
    )
    assert isinstance(graph, Graph), text
    return graph


def focus(graph):
    return sorted(str(node).rpartition("/")[2] for node in graph.objects(None, SH.focusNode))


def value(graph):
    return [term.toPython() for term in graph.objects(None, SH.value)]


@pytest.mark.parametrize("group", GROUPS, ids=["grouped", "one group"])
@pytest.mark.parametrize("form", FORMS)
@pytest.mark.parametrize("name", ["max", "a", "zz", "limit"])
def test_at_most_a_parameter(form, group, name):
    query = FORMS[form].format(group=group, count=f"COUNT(?x) > ${name}", n=f"?n > ${name}")
    assert focus(report(query, parameter=name)) == ["a"]


@pytest.mark.parametrize("component", [False, True], ids=["sparql", "component"])
@pytest.mark.parametrize("group", GROUPS, ids=["grouped", "one group"])
@pytest.mark.parametrize("form", FORMS)
@pytest.mark.parametrize("variable", CONDITIONS)
def test_the_shape_and_its_graph(form, group, variable, component):
    condition = CONDITIONS[variable]
    query = FORMS[form].format(
        group=group, count=f"COUNT(?x) > 2 && {condition}", n=f"?n > 2 && {condition}"
    )
    assert focus(report(query, component=component)) == ["a"]


@pytest.mark.parametrize(
    ("condition", "limit"),
    [
        ("SUM(?x) > $max", "5"),
        ("STRLEN(GROUP_CONCAT(STR(?x); separator='')) > $max", "2"),
        ("MAX(?x) > $max", "2"),
        ("COUNT(DISTINCT ?x) > $max", "2"),
        ("SUM(?x + $max) > 10", "2"),
        ("COUNT(?x) > 2 && SAMPLE($max) = $max", "2"),
    ],
)
@pytest.mark.parametrize("group", GROUPS, ids=["grouped", "one group"])
def test_every_aggregate(condition, limit, group):
    query = f"SELECT $this WHERE {{ $this :p ?x }} {group} HAVING ({condition})"
    assert focus(report(query, parameter="max", value=limit)) == ["a"]


def test_a_node_without_values_counts_zero_only_without_group_by():
    query = "SELECT $this WHERE {{ $this :p ?x }} {} HAVING (COUNT(?x) < $min)"
    assert focus(report(query.format(""), parameter="min", value="1")) == ["none"]
    assert focus(report(query.format("GROUP BY $this"), parameter="min", value="1")) == []


@pytest.mark.parametrize("group", GROUPS, ids=["grouped", "one group"])
def test_an_expression_in_the_select(group):
    query = "SELECT $this (COUNT(?x) - $max AS ?value) WHERE {{ $this :p ?x }} {} HAVING (COUNT(?x) > 2)"
    assert value(report(query.format(group), parameter="max")) == [1]
    query = "SELECT $this ({} AS ?value) WHERE {{ $this :p ?x }} {} HAVING (COUNT(?x) > 2)"
    for component in (False, True):
        for expression in ("$currentShape = :S", "isBlank($shapesGraph)"):
            found = report(query.format(expression, group), component=component)
            assert value(found) == [True], expression


@pytest.mark.parametrize("target", [1, 2, 3])
def test_order_after_grouping(target):
    query = """SELECT $this ?value WHERE {{ $this :p ?value }} GROUP BY $this ?value
        HAVING (COUNT(*) = 1) ORDER BY DESC({}) LIMIT 1"""
    found = report(query.format("?value = $max"), parameter="max", value=str(target))
    assert Literal(target) in set(found.objects(None, SH.value))
    for condition in ("$currentShape = :S", "isBlank($shapesGraph)"):
        for component in (False, True):
            ordered = report(query.format(f"?value = {target} && {condition}"), component=component)
            assert Literal(target) in set(ordered.objects(None, SH.value))


@pytest.mark.parametrize("group", ["GROUP BY ?this", "GROUP BY ?this $min"])
def test_a_target_type_with_a_parameter(group):
    shapes = f"""{SHAPES} :Many a sh:SPARQLTargetType ; sh:prefixes <http://e/> ;
            sh:parameter [ sh:path :min ] ;
            sh:select "SELECT ?this WHERE {{ ?this :p ?x }} {group} HAVING (COUNT(?x) > $min)" .
        :Checked a sh:NodeShape ; sh:target [ a :Many ; :min 2 ] ; sh:nodeKind sh:Literal ."""
    _, graph, _ = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=True,
    )
    assert focus(graph) == ["a"]


@pytest.mark.parametrize(
    ("subquery", "expected"),
    [
        ("SELECT $this (COUNT(?x) AS ?n) WHERE { $this :p ?x } HAVING ($this = :a)", ("a", 3)),
        ("SELECT $this ?n WHERE { $this :p ?n } GROUP BY ?n HAVING ($this = :b)", ("b", 1)),
    ],
    ids=["one group", "grouped"],
)
def test_a_rule_that_uses_the_focus_node_after_grouping(subquery, expected):
    shapes = f"""{SHAPES} :S sh:rule [ a sh:SPARQLRule ; sh:prefixes <http://e/> ; sh:construct
        '''CONSTRUCT {{ $this :found ?n }} WHERE {{ {{ {subquery} }} }}''' ] ."""
    inferred = pyshacl_turbo.shacl_rules(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=True,
    )
    node, number = expected
    found = set(inferred.subject_objects(URIRef("http://e/found")))
    assert found == {(URIRef(f"http://e/{node}"), Literal(number))}
