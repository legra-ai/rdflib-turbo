"""Equal literals count as one, also if other values lie between their spellings (ADR 0097).

In the order of texts, capitals come first: `"x"@de` lies between `"x"@EN-GB` and
`"x"@en-gb`. Code that sorts texts and then looks at neighbours would see two values.
Every value here has such neighbours, and every answer is that of the same graph with its
tags in lower case. For SHACL it is that of pySHACL too.
"""

import random

import pyshacl
import pyshacl_turbo
import pytest
import rdflib
import rdflib_turbo
from rdflib import OWL, RDF, RDFS, SH, BNode, Literal, URIRef
from rdflib_turbo.compare import graph_diff, isomorphic

# In the order of their texts: three spellings, with something else between each two.
TAGS = ("EN-GB", "de", "en-GB", "en-ab", "en-gb")
P, Q = URIRef("urn:p:p"), URIRef("urn:p:q")
NODES = tuple(URIRef(f"urn:n:{index}") for index in range(4))


def test_every_two_spellings_have_a_neighbour_between_them():
    assert sorted(TAGS) == list(TAGS)
    assert [tag.lower() == "en-gb" for tag in TAGS] == [True, False, True, False, True]


def rows(choices, nodes=NODES):
    """Statements with each text in all spellings, in a random order."""
    found = [
        (choices.choice(nodes), choices.choice((P, Q)), Literal(text, lang=tag))
        for text in "xy"
        for tag in TAGS
        for _ in range(3)
    ]
    found += [
        (choices.choice(nodes), choices.choice((P, Q)), choices.choice(nodes)) for _ in range(5)
    ]
    choices.shuffle(found)
    return found


def fold(term):
    if isinstance(term, Literal) and term.language:
        return Literal(str(term), lang=term.language.lower())
    return term


def folded(statements):
    return [tuple(map(fold, statement)) for statement in statements]


def graph_of(statements, library=rdflib_turbo):
    graph = library.Graph()
    for statement in statements:
        graph.add(statement)
    return graph


def text(term):
    return None if term is None else fold(term).n3()


QUERIES = (
    "SELECT ?o { ?s ?p ?o } ORDER BY ?o",
    "SELECT DISTINCT ?o { ?s ?p ?o } ORDER BY DESC(?o)",
    "SELECT (MIN(?o) AS ?a) (MAX(?o) AS ?b) { ?s ?p ?o FILTER isLiteral(?o) }",
    "SELECT (COUNT(DISTINCT ?o) AS ?n) { ?s ?p ?o }",
    "SELECT ?o (COUNT(*) AS ?n) { ?s ?p ?o } GROUP BY ?o ORDER BY ?o",
    "SELECT ?s (COUNT(DISTINCT ?o) AS ?n) { ?s (<urn:p:p>|<urn:p:q>) ?o } GROUP BY ?s ORDER BY ?s",
    "SELECT ?s ?o { ?s (<urn:p:p>|<urn:p:q>)+ ?o } ORDER BY ?s ?o",
    "SELECT ?s ?t { ?s <urn:p:p> ?o . ?t <urn:p:q> ?o } ORDER BY ?s ?t",
)


@pytest.mark.parametrize("query", QUERIES)
def test_queries_answer_as_for_lower_case(query):
    for seed in range(12):
        statements = rows(random.Random(seed))
        found, expected = (
            [tuple(map(text, row)) for row in graph_of(source).query(query)]
            for source in (statements, folded(statements))
        )
        assert found == expected, seed


SCHEMA = (
    (P, RDFS.subPropertyOf, URIRef("urn:p:r")),
    (Q, RDFS.subPropertyOf, URIRef("urn:p:r")),
    (URIRef("urn:p:r"), RDF.type, OWL.TransitiveProperty),
    (NODES[0], OWL.sameAs, NODES[1]),
)


@pytest.mark.parametrize("mode", ["rdfs", "owlrl"])
def test_inference_concludes_what_it_concludes_for_lower_case(mode):
    for seed in range(4):
        statements = [*SCHEMA, *rows(random.Random(seed))]
        found, expected = graph_of(statements), graph_of(folded(statements))
        written = {tuple(term.n3() for term in statement) for statement in found}
        for graph in (found, expected):
            graph.infer(inference=mode)
        assert len(found) == len(expected)
        assert set(folded(found)) == set(expected)
        assert written <= {tuple(term.n3() for term in statement) for statement in found}


def test_canonical_forms_are_those_of_lower_case():
    for seed in range(20):
        choices = random.Random(seed)
        nodes = [BNode() for _ in range(4)]
        statements = rows(choices, nodes)
        found = graph_of(statements)
        # An exact copy with other blank nodes, and one in lower case.
        others = {node: BNode() for node in nodes}
        copied = [tuple(others.get(term, term) for term in statement) for statement in found]
        choices.shuffle(copied)
        for other in (graph_of(copied), graph_of(folded(copied))):
            assert found.canonicalize() == other.canonicalize()
            assert isomorphic(found, other)
            assert found.isomorphic(other)
            both, first, second = graph_diff(found, other)
            assert (len(both), len(first), len(second)) == (len(found), 0, 0)


PATHS = (
    "<urn:p:p>",
    "[ sh:alternativePath ( <urn:p:p> <urn:p:q> ) ]",
    "[ sh:alternativePath ( <urn:p:q> <urn:p:p> ) ]",
    "[ sh:oneOrMorePath <urn:p:p> ]",
    "[ sh:zeroOrMorePath [ sh:alternativePath ( <urn:p:p> <urn:p:q> ) ] ]",
    "( <urn:p:p> <urn:p:q> )",
    "[ sh:zeroOrOnePath <urn:p:q> ]",
)
CONSTRAINTS = (
    "sh:minCount 3",
    "sh:maxCount 2",
    "sh:uniqueLang true",
    'sh:qualifiedMinCount 2 ; sh:qualifiedValueShape [ sh:languageIn ( "en" ) ]',
    'sh:qualifiedMaxCount 1 ; sh:qualifiedValueShape [ sh:languageIn ( "EN" "de" ) ]',
    'sh:in ( "x"@EN-gb "y"@DE <urn:n:1> )',
    'sh:hasValue "x"@EN-gb',
    "sh:equals <urn:p:q>",
    "sh:disjoint <urn:p:q>",
    "sh:nodeKind sh:IRI",
)


def results(library, data, shapes):
    conforms, report, _ = library.validate(data, shacl_graph=shapes)
    found = [
        tuple(
            text(report.value(result, name))
            for name in (SH.focusNode, SH.sourceConstraintComponent, SH.value)
        )
        for result in report.objects(None, SH.result)
    ]
    return conforms, sorted(found, key=str)


@pytest.mark.parametrize("path", PATHS)
def test_shacl_counts_equal_values_once_as_pyshacl_does(path):
    shapes = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n" + "".join(
        f"[] a sh:NodeShape ; sh:targetNode <urn:n:0>, <urn:n:1>, <urn:n:2>, <urn:n:3> ;"
        f" sh:property [ sh:path {path} ; {constraint} ] .\n"
        for constraint in CONSTRAINTS
    )
    originals, natives = (
        library.Graph().parse(data=shapes, format="turtle") for library in (rdflib, rdflib_turbo)
    )
    for seed in range(4):
        statements = rows(random.Random(seed))
        expected = results(pyshacl, graph_of(statements, rdflib), originals)
        assert results(pyshacl_turbo, graph_of(statements), natives) == expected
        assert results(pyshacl_turbo, graph_of(folded(statements)), natives) == expected


def test_a_result_shows_the_spelling_of_its_own_statement():
    data, shapes = (
        rdflib_turbo.Graph().parse(data=document, format="turtle")
        for document in (
            """<urn:a> <urn:p:p> "x"@EN-GB, "x"@de . <urn:b> <urn:p:p> "x"@en-gb, "x"@en-ab .""",
            """@prefix sh: <http://www.w3.org/ns/shacl#> .
            <urn:S> a sh:NodeShape ; sh:targetNode <urn:b>, <urn:a> ;
              sh:property [ sh:path [ sh:oneOrMorePath <urn:p:p> ] ; sh:nodeKind sh:IRI ] .""",
        )
    )
    _, report, _ = pyshacl_turbo.validate(data, shacl_graph=shapes)
    assert {
        (str(report.value(result, SH.focusNode)), report.value(result, SH.value).language)
        for result in report.objects(None, SH.result)
    } == {("urn:a", "EN-GB"), ("urn:a", "de"), ("urn:b", "en-gb"), ("urn:b", "en-ab")}
