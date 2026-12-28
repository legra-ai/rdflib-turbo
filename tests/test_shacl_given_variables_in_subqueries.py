"""Subqueries that use a variable with a given value, without returning it.

In a rule the variable is `$this`, in a target type and in a SPARQL function it is a parameter.
The SHACL 1.2 draft gives it its value in every basic graph pattern, so also in a subquery.
"""

import logging

import pyshacl_turbo
import pytest
from rdflib import Graph, URIRef
from rdflib.namespace import SH

DATA = "@prefix : <http://e/> . :a a :T ; :p 1, 2, 3 . :b a :T ; :p 1 ."
PREFIXES = """
@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<http://e/> sh:declare [ sh:prefix "" ; sh:namespace "http://e/"^^xsd:anyURI ] .
"""


def names(terms):
    return sorted(str(term).rpartition("/")[2] for term in terms)


def validate(shapes):
    _, report, text = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=PREFIXES + shapes, format="turtle"),
        advanced=True,
    )
    assert isinstance(report, Graph), text
    return names(report.objects(None, SH.focusNode))


@pytest.mark.parametrize(
    "where",
    [
        "{ SELECT ?n WHERE { $this :p ?n } } FILTER (?n > 2)",
        "{ SELECT DISTINCT ?n WHERE { $this :p ?n } ORDER BY DESC(?n) LIMIT 1 } FILTER (?n > 2)",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x } } FILTER (?n > 2)",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x } HAVING (COUNT(?x) > 2) }",
        "{ SELECT (COUNT(?x) AS ?n) WHERE { ?s :p ?x } HAVING ($this = :a) }",
        "{ SELECT ?x WHERE { ?s :p ?x FILTER ($this = :a) } GROUP BY ?x }",
        "{ SELECT ?m WHERE { { SELECT (MAX(?x) AS ?m) WHERE { $this :p ?x } } } } FILTER (?m > 2)",
        "{ SELECT ?n WHERE { { $this :p ?n } UNION { $this :q ?n } } } FILTER (?n > 2)",
        "$this a :T FILTER EXISTS { { SELECT ?n WHERE { $this :p ?n } } FILTER (?n > 2) }",
        "$this a :T FILTER NOT EXISTS { SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x }"
        " HAVING (COUNT(?x) < 3) }",
    ],
)
def test_a_rule_only_finds_its_focus_node(where):
    shapes = f"""{PREFIXES} :S a sh:NodeShape ; sh:targetClass :T ;
        sh:rule [ a sh:SPARQLRule ; sh:prefixes <http://e/> ;
            sh:construct "CONSTRUCT {{ $this a :Busy }} WHERE {{ {where} }}" ] ."""
    inferred = pyshacl_turbo.shacl_rules(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=True,
    )
    assert names(inferred.subjects(None, URIRef("http://e/Busy"))) == ["a"]


def inferred(construct):
    shapes = f"""{PREFIXES} :S a sh:NodeShape ; sh:targetClass :T ;
        sh:rule [ a sh:SPARQLRule ; sh:prefixes <http://e/> ; sh:construct "{construct}" ] ."""
    graph = pyshacl_turbo.shacl_rules(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes, format="turtle"),
        advanced=True,
    )
    found = graph.subject_objects(URIRef("http://e/found"))
    return sorted((str(s)[-1], str(o).rpartition("/")[2]) for s, o in found)


def test_a_rule_counts_for_its_focus_node_only():
    query = "SELECT (COUNT(?x) AS ?n) WHERE { $this :p ?x }"
    assert inferred(f"CONSTRUCT {{ $this :found ?n }} WHERE {{ {{ {query} }} }}") == [
        ("a", "3"),
        ("b", "1"),
    ]


@pytest.mark.parametrize(
    "query",
    [
        "SELECT ?s WHERE { ?s a :T FILTER (?s != $this) }",
        "SELECT ?s WHERE { ?s :p ?x } GROUP BY ?s HAVING (COUNT(?x) > 0 && ?s != $this)",
    ],
)
def test_a_rule_finds_the_other_nodes(query):
    assert inferred(f"CONSTRUCT {{ $this :found ?s }} WHERE {{ {{ {query} }} }}") == [
        ("a", "b"),
        ("b", "a"),
    ]


@pytest.mark.parametrize(
    "where",
    [
        "?this a :T FILTER NOT EXISTS { { SELECT ?this (MAX(?n) AS ?m) WHERE { ?this :p ?n }"
        " GROUP BY ?this } FILTER (?m <= $max) }",
        "?this a :T FILTER NOT EXISTS { SELECT ?this WHERE { ?this :p ?n } GROUP BY ?this"
        " HAVING (MAX(?n) <= $max) }",
        "{ SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max) } }",
        "{ SELECT ?this (COUNT(?x) AS ?n) WHERE { ?this :p ?x } GROUP BY ?this"
        " HAVING (COUNT(?x) > $max) }",
        "{ SELECT ?this WHERE { { SELECT ?this ?n WHERE { ?this :p ?n FILTER (?n > $max) } } } }",
        "?this a :T FILTER EXISTS { SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max) } }",
        "{ SELECT ?this WHERE { VALUES $max { 1 2 } ?this :p 3 } }",
        "?this :p 3 MINUS { SELECT ?this WHERE { ?this :p ?n FILTER (?n > $max + 1) } }",
        "?this :p ?x { SELECT (MIN(?y) + $max AS ?m) WHERE { ?s :p ?y } } FILTER (?x = ?m)",
    ],
)
def test_a_target_type_finds_its_focus_nodes(where):
    shapes = f""":Above a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
            sh:prefixes <http://e/> ; sh:parameter [ sh:path :max ] ;
            sh:select "SELECT ?this WHERE {{ {where} }}" .
        :S a sh:NodeShape ; sh:target [ a :Above ; :max 2 ] ; sh:nodeKind sh:Literal ."""
    assert validate(shapes) == ["a"]


@pytest.mark.parametrize(
    "query",
    [
        'sh:select "SELECT ?n WHERE { { SELECT (COUNT(?x) AS ?n) WHERE { $node :p ?x } } }"',
        'sh:select "SELECT ?n WHERE { { SELECT (?x AS ?n) WHERE { $node :p ?x } ORDER BY DESC(?x) } }"',
        'sh:select "SELECT (MAX(?m) AS ?n) WHERE { { SELECT ?m WHERE { $node :p ?m } } }"',
    ],
)
def test_a_sparql_function_uses_its_argument(query):
    shapes = f""":count a sh:SPARQLFunction ; sh:prefixes <http://e/> ;
            sh:parameter [ sh:path :node ] ; sh:returnType xsd:integer ; {query} .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:count($this) > 2) }}" ] ."""
    assert validate(shapes) == ["a"]


@pytest.mark.parametrize(("arguments", "expected"), [("$this, 3", ["a"]), ("$this", ["a", "b"])])
def test_an_argument_that_is_left_out_is_an_ordinary_variable(arguments, expected):
    shapes = f""":has a sh:SPARQLFunction ; sh:prefixes <http://e/> ; sh:returnType xsd:boolean ;
            sh:parameter [ sh:path :node ; sh:order 1 ] ,
                [ sh:path :value ; sh:order 2 ; sh:optional true ] ;
            sh:ask "ASK {{ {{ SELECT ?p WHERE {{ $node ?p $value FILTER (?p = :p) }} }} }}" .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:has({arguments})) }}" ] ."""
    assert validate(shapes) == expected


@pytest.mark.parametrize(
    "ask",
    [
        "ASK { { SELECT ?x WHERE { $node :p ?x FILTER (?x > $min) } } }",
        "ASK { { SELECT $node WHERE { $node :p ?x } GROUP BY $node HAVING (COUNT(?x) > $min) } }",
        "ASK { $node a :T FILTER NOT EXISTS { SELECT (COUNT(?x) AS ?n) WHERE { $node :p ?x }"
        " HAVING (COUNT(?x) <= $min) } }",
    ],
)
def test_an_ask_function_uses_its_arguments(ask):
    shapes = f""":more a sh:SPARQLFunction ; sh:prefixes <http://e/> ; sh:returnType xsd:boolean ;
            sh:parameter [ sh:path :node ; sh:order 1 ] , [ sh:path :min ; sh:order 2 ] ;
            sh:ask "{ask}" .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:more($this, 2)) }}" ] ."""
    assert validate(shapes) == ["a"]


# MINUS removes a row only if both sides share a variable. A subquery shares what it returns, and a
# side with a pattern of its own has all the given values.
@pytest.mark.parametrize(
    ("where", "expected"),
    [
        ("$given :p ?x MINUS { SELECT ?y WHERE { $given :p ?y } }", ["a", "b"]),
        ("$given :p ?x MINUS { SELECT ?y WHERE { ?s :p ?y } }", ["a", "b"]),
        ("$given :p ?x MINUS { { SELECT ?y WHERE { ?s :p ?y } } }", ["a", "b"]),
        ("$given :p ?x MINUS { SELECT DISTINCT ?y WHERE { ?s :p ?y } LIMIT 1 }", ["a", "b"]),
        ("$given :p ?x MINUS { SELECT ?y WHERE { { SELECT ?y WHERE { ?s :p ?y } } } }", ["a", "b"]),
        ("{ SELECT ?x WHERE { ?s :p ?x } } MINUS { $given :p ?y }", ["a", "b"]),
        ("$given :p ?x MINUS { SELECT ?x WHERE { $given :p ?x FILTER (?x < 2) } }", ["a"]),
        ("$given :p ?x MINUS { SELECT (COUNT(?y) AS ?x) WHERE { $given :p ?y } }", ["a"]),
        ("$given :p ?x MINUS { SELECT $given WHERE { $given :p 3 } }", ["b"]),
        (
            "$given :p ?x MINUS { SELECT $given WHERE { { SELECT ?y WHERE { ?s :p ?y } } } }",
            ["a", "b"],
        ),
        (
            "$given :p ?x MINUS { SELECT $given WHERE { { SELECT ?y WHERE { ?s :p ?y } } }"
            " GROUP BY $given }",
            [],
        ),
        ("$given :p ?x MINUS { $given :p 3 }", ["b"]),
        ("$given :p ?x MINUS { ?s :p ?y }", []),
        ("$given :p ?x MINUS { ?s :p ?y { SELECT ?z WHERE { ?t :p ?z } } }", []),
        ("$given :p ?x OPTIONAL { SELECT ?y WHERE { ?s :q ?y } }", ["a", "b"]),
        # A group without a pattern has the given values too.
        ("$given :p ?x MINUS { FILTER ($given = :a) }", ["b"]),
        ("$given :p ?x MINUS { BIND (1 AS ?y) }", []),
        ("$given :p ?x MINUS { BIND ($given AS ?y) FILTER (?y = :a) }", ["b"]),
        ("$given :p ?x MINUS { BIND (3 AS ?x) }", ["a", "b"]),
        (
            "$given :p ?x MINUS { { FILTER ($given = :a) } UNION { SELECT ?y WHERE { ?s :q ?y } } }",
            ["b"],
        ),
        ("$given :p ?x MINUS { OPTIONAL { SELECT ?y WHERE { ?s :p ?y } } }", []),
        ("$given :p ?x MINUS { MINUS { FILTER ($given = :a) } }", ["a"]),
        ("$given :p ?x MINUS { { FILTER ($given = :a) } { SELECT ?y WHERE { ?s :p ?y } } }", ["b"]),
        (
            "$given :p ?x MINUS { FILTER ($given = :a) { SELECT ?y WHERE { ?s :p ?y } } }",
            ["a", "b"],
        ),
        ("$given :p ?x MINUS { SELECT ?y WHERE { BIND (1 AS ?y) } }", ["a", "b"]),
        ("BIND (1 AS ?x) MINUS { $given :p 3 }", ["b"]),
        ("FILTER ($given = :a) MINUS { $given :p 4 }", ["a"]),
        ("OPTIONAL { $given :p 3 } MINUS { FILTER ($given = :a) }", ["b"]),
        ("MINUS { FILTER ($given = :a) }", ["b"]),
    ],
)
def test_minus_shares_what_a_subquery_returns(where, expected):
    construct = f"CONSTRUCT {{ $this :found 1 }} WHERE {{ {where.replace('$given', '$this')} }}"
    assert [node for node, _ in inferred(construct)] == expected
    shapes = f""":holds a sh:SPARQLFunction ; sh:prefixes <http://e/> ; sh:returnType xsd:boolean ;
            sh:parameter [ sh:path :given ] ; sh:ask "ASK {{ {where} }}" .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:sparql [ sh:prefixes <http://e/> ;
            sh:select "SELECT $this WHERE {{ $this a :T FILTER (:holds($this)) }}" ] ."""
    assert validate(shapes) == expected


@pytest.mark.parametrize(
    ("where", "expected"),
    [
        ("?this :p ?x MINUS { SELECT ?y WHERE { ?s :p ?y FILTER (?y > $max) } }", ["a", "b"]),
        ("?this :p ?x MINUS { SELECT ?y WHERE { ?s :p ?y } }", ["a", "b"]),
        ("?this :p $max MINUS { SELECT ?y WHERE { ?s :p ?y } }", ["a"]),
        ("?this :p ?x MINUS { SELECT ?this WHERE { ?this :p ?y FILTER (?y > $max) } }", ["b"]),
        ("?this :p ?x MINUS { SELECT $max WHERE { ?s :p $max } }", []),
        ("?this :p ?x MINUS { ?s :p $max }", []),
        ("?this :p ?x MINUS { FILTER ($max > 2) }", ["a", "b"]),
        ("?this :p ?x MINUS { FILTER ($max = 2) }", []),
        ("?this :p ?x MINUS { BIND (1 AS ?y) }", []),
        ("?this :p ?x MINUS { BIND (1 AS ?x) }", ["a"]),
    ],
)
def test_minus_in_a_target_type(where, expected):
    shapes = f""":Rest a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
            sh:prefixes <http://e/> ; sh:parameter [ sh:path :max ] ;
            sh:select "SELECT ?this WHERE {{ {where} }}" .
        :S a sh:NodeShape ; sh:target [ a :Rest ; :max 2 ] ; sh:nodeKind sh:Literal ."""
    assert sorted(set(validate(shapes))) == expected


def test_minus_in_a_function_does_not_invent_a_violation():
    shapes = """:holds a sh:SPARQLFunction ; sh:prefixes <http://e/> ; sh:returnType xsd:boolean ;
            sh:parameter [ sh:path :given ] ;
            sh:ask "ASK { $given :p ?x MINUS { SELECT ?y WHERE { ?s :p ?y } } }" .
        :S a sh:NodeShape ; sh:targetClass :T ; sh:expression [ :holds ( sh:this ) ] ."""
    assert validate(shapes) == []


@pytest.mark.parametrize(
    ("where", "expected"),
    [
        ("?x a :T OPTIONAL { ?this :p 4 . ?x :p 4 }", []),
        ("{ ?this :p 3 } UNION { ?x a :T }", ["a"]),
        ("BIND (1 AS ?x) OPTIONAL { ?this :p ?x FILTER (?x > $max) }", []),
    ],
)
def test_a_target_type_skips_rows_without_a_focus_node(where, expected):
    shapes = f""":Some a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
            sh:prefixes <http://e/> ; sh:parameter [ sh:path :max ] ;
            sh:select "SELECT ?this WHERE {{ {where} }}" .
        :S a sh:NodeShape ; sh:target [ a :Some ; :max 2 ] ; sh:nodeKind sh:Literal .
        :O a sh:NodeShape ; sh:targetNode :b ; sh:nodeKind sh:Literal ."""
    assert validate(shapes) == [*expected, "b"]


def target(select, kind):
    """A shape :S that every node violates, with this query as its target."""
    query = f'sh:prefixes <http://e/> ; sh:select "{select}"'
    if kind == "target":
        shapes = f":S sh:target [ a sh:SPARQLTarget ; {query} ]"
    else:
        shapes = f""":Some a sh:SPARQLTargetType ; rdfs:subClassOf sh:Target ;
            sh:parameter [ sh:path :max ] ; {query} . :S sh:target [ a :Some ; :max 2 ]"""
    return shapes + " ; a sh:NodeShape ; sh:nodeKind sh:Literal ."


# SHACL-AF, section 3.1: the query must have the result variable `this`.
@pytest.mark.parametrize(
    "select",
    [
        "SELECT ?x WHERE { ?x a :T }",
        "SELECT ?ths WHERE { ?ths a :T }",
        "SELECT ?x WHERE { ?x a :None }",
        "SELECT * WHERE { ?x a :T }",
    ],
)
@pytest.mark.parametrize("kind", ["target", "target type"])
def test_a_target_query_that_does_not_return_this_is_an_error(select, kind):
    with pytest.raises(ValueError, match="this"):
        validate(target(select, kind))


# Without a value for `this` there is no target node, and that is no error. But a check that can
# never find a node must not look like one that passed.
@pytest.mark.parametrize(
    "select",
    [
        "SELECT ?this WHERE { }",
        "SELECT ?this WHERE { ?ths a :T }",
        "SELECT ?this WHERE { ?x a :T FILTER (?this = :a) }",
        "SELECT ?this WHERE { ?x a :T MINUS { ?this :p 1 } }",
        "SELECT ?this WHERE { { SELECT ?this WHERE { ?x a :T } } }",
        "SELECT ?this WHERE { ?x a :T } GROUP BY ?this",
        "SELECT ?this WHERE { ?ths a :None }",
    ],
)
@pytest.mark.parametrize("kind", ["target", "target type"])
def test_a_target_query_that_never_sets_this_gives_a_warning(caplog, select, kind):
    other = " :Other a sh:NodeShape ; sh:targetNode :b ; sh:nodeKind sh:Literal ."
    with caplog.at_level(logging.WARNING, logger="rdflib_turbo.shacl"):
        assert validate(target(select, kind) + other) == ["b"]
    [warning] = [r.getMessage() for r in caplog.records if r.name == "rdflib_turbo.shacl"]
    assert "<http://e/S>" in warning and "?this" in warning


@pytest.mark.parametrize("kind", ["target", "target type"])
@pytest.mark.parametrize(
    ("select", "expected"),
    [
        ("SELECT ?this WHERE { ?this a :T }", None),
        ("SELECT ?this WHERE { ?this a :None }", []),
        ("SELECT ?this WHERE { ?x a :T OPTIONAL { ?this a :None } }", []),
    ],
)
def test_there_is_no_warning_if_the_data_decide(caplog, select, expected, kind):
    with caplog.at_level(logging.WARNING, logger="rdflib_turbo.shacl"):
        found = validate(target(select, kind))
    assert found if expected is None else found == expected
    assert not caplog.records


@pytest.mark.parametrize("kind", ["target", "target type"])
@pytest.mark.parametrize(
    "property_shape",
    [
        "",
        ":S sh:path :p .",
        ":S sh:path :p . :Other a sh:NodeShape ; sh:targetNode :a ; sh:property :S .",
    ],
)
def test_a_deactivated_shape_gives_neither_an_error_nor_a_warning(caplog, property_shape, kind):
    shapes = target("SELECT ?this WHERE { ?x a :T }", kind) + " :S sh:deactivated true . "
    if property_shape:
        shapes = shapes.replace("a sh:NodeShape", "a sh:PropertyShape")
    with caplog.at_level(logging.WARNING, logger="rdflib_turbo.shacl"):
        assert validate(shapes + property_shape) == []
    assert not caplog.records
