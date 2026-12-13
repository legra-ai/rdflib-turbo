"""RDF 1.2 terms through parsing, storage, SPARQL and the Python boundary (ADR 0086)."""

import pickle

import pytest
import rdflib_turbo
from rdflib import BNode, Literal, URIRef
from rdflib.graph import Graph as RDFLibGraph
from rdflib.namespace import NamespaceManager
from rdflib_turbo import (
    MAX_TRIPLE_TERM_DEPTH,
    BaseDirection,
    DirectionalLiteral,
    TripleTerm,
    TripleTermNestingError,
    UnrepresentableTermError,
)

EX = "http://example.org/"
REIFIES = URIRef("http://www.w3.org/1999/02/22-rdf-syntax-ns#reifies")
S, P, OBJ, R = (URIRef(EX + name) for name in ("s", "p", "o", "r"))

TURTLE12 = """
PREFIX : <http://example.org/>
VERSION "1.2"
:s :p :o ~ :r {| :source :doc |} .
:s :q <<( :a :b "مرحبا"@ar--rtl )>> .
:s :label "hello"@en--ltr, "hello"@en .
"""


def parsed() -> rdflib_turbo.Graph:
    return rdflib_turbo.Graph().parse(data=TURTLE12, format="turtle")


def nested(depth: int):
    term = Literal("leaf")
    for _ in range(depth):
        term = TripleTerm(S, P, term)
    return term


def test_turtle12_reifiers_annotations_and_directions_parse_into_typed_terms():
    graph = parsed()
    reified = graph.value(R, REIFIES)
    assert reified == TripleTerm(S, P, OBJ)
    assert type(reified) is TripleTerm
    assert graph.value(R, URIRef(EX + "source")) == URIRef(EX + "doc")
    assert (S, P, OBJ) in graph
    quoted = graph.value(S, URIRef(EX + "q"))
    assert isinstance(quoted, TripleTerm)
    assert quoted.object == DirectionalLiteral("مرحبا", "ar", BaseDirection.RTL)
    labels = set(graph.objects(S, URIRef(EX + "label")))
    assert labels == {DirectionalLiteral("hello", "en", "ltr"), Literal("hello", lang="en")}


def test_triple_terms_round_trip_through_mutation_membership_and_removal():
    graph = rdflib_turbo.Graph()
    inner = TripleTerm(BNode("b0"), P, DirectionalLiteral("x", "ar", "rtl"))
    outer = TripleTerm(S, P, inner)
    graph.add((S, R, outer))
    assert (S, R, outer) in graph
    assert (None, None, inner) not in graph
    assert list(graph.triples((None, None, outer))) == [(S, R, outer)]
    restored = graph.value(S, R)
    assert restored.object.subject == BNode("b0")
    assert restored.object.object.direction is BaseDirection.RTL
    graph.remove((S, R, outer))
    assert len(graph) == 0


def test_serializers_write_rdf12_syntax_that_parses_back():
    graph = parsed()
    for syntax in ("nt", "turtle"):
        text = graph.serialize(format=syntax)
        assert "<<(" in text and "@ar--rtl" in text
        assert rdflib_turbo.Graph().parse(data=text, format=syntax).isomorphic(graph)


def test_sparql_selects_and_constructs_triple_terms_and_directions():
    graph = parsed()
    rows = graph.query("SELECT ?t WHERE { ?r <%s> ?t }" % REIFIES)
    assert [row[0] for row in rows] == [TripleTerm(S, P, OBJ)]
    rows = graph.query("SELECT ?o WHERE { ?s <http://example.org/q> ?t . BIND(OBJECT(?t) AS ?o) }")
    assert [row[0] for row in rows] == [DirectionalLiteral("مرحبا", "ar", "rtl")]
    built = graph.query("CONSTRUCT { ?r <urn:t> ?t } WHERE { ?r <%s> ?t }" % REIFIES).graph
    assert set(built) == {(R, URIRef("urn:t"), TripleTerm(S, P, OBJ))}
    bound = graph.query("ASK { ?r <%s> ?t }" % REIFIES, initBindings={"t": TripleTerm(S, P, OBJ)})
    assert bound.askAnswer


def test_native_dataset_query_results_restore_rdf12_terms():
    store = rdflib_turbo.Store()
    store.parse(data=TURTLE12, format="turtle")
    selected = store.query(
        "SELECT ?t ?l WHERE { ?s <http://example.org/q> ?t ; <http://example.org/label> ?l }"
    )
    assert {row[1] for row in selected} == {
        DirectionalLiteral("hello", "en", "ltr"),
        Literal("hello", lang="en"),
    }
    assert {row[0] for row in selected} == {
        TripleTerm(URIRef(EX + "a"), URIRef(EX + "b"), DirectionalLiteral("مرحبا", "ar", "rtl"))
    }
    built = store.query("CONSTRUCT { ?r <urn:t> ?t } WHERE { ?r <%s> ?t }" % REIFIES).graph
    assert set(built.objects()) == {TripleTerm(S, P, OBJ)}


def test_nesting_is_bounded_identically_in_python_and_in_the_parser():
    assert MAX_TRIPLE_TERM_DEPTH == 32
    deepest = nested(MAX_TRIPLE_TERM_DEPTH)
    assert deepest.depth == MAX_TRIPLE_TERM_DEPTH
    graph = rdflib_turbo.Graph()
    graph.add((S, P, deepest))
    assert graph.value(S, P) == deepest
    with pytest.raises(TripleTermNestingError):
        TripleTerm(S, P, deepest)
    document = "<urn:s> <urn:p> " + "<<( <urn:s> <urn:p> " * 33 + '"x"' + " )>>" * 33 + " .\n"
    with pytest.raises(TripleTermNestingError):
        rdflib_turbo.Graph().parse(data=document, format="nt")
    accepted = "<urn:s> <urn:p> " + "<<( <urn:s> <urn:p> " * 32 + '"x"' + " )>>" * 32 + " .\n"
    assert len(rdflib_turbo.Graph().parse(data=accepted, format="nt")) == 1


def test_triple_term_components_are_validated():
    with pytest.raises(TypeError, match="subject"):
        TripleTerm(Literal("x"), P, OBJ)
    with pytest.raises(TypeError, match="predicate"):
        TripleTerm(S, BNode(), OBJ)
    with pytest.raises(TypeError, match="object"):
        TripleTerm(S, P, "plain string")


def test_triple_term_identity_text_and_pickling():
    term = TripleTerm(
        S, P, Literal("1", datatype=URIRef("http://www.w3.org/2001/XMLSchema#integer"))
    )
    assert str(term) == f'<<( <{S}> <{P}> "1"^^<http://www.w3.org/2001/XMLSchema#integer> )>>'
    assert term == TripleTerm(S, P, term.object) and hash(term) == hash(
        TripleTerm(S, P, term.object)
    )
    assert term != TripleTerm(S, P, Literal("1"))
    assert term.subject == S and term.predicate == P and term.depth == 1
    assert term.toPython() is term
    assert pickle.loads(pickle.dumps(term)) == term
    assert repr(term).startswith("rdflib_turbo.TripleTerm(")
    manager = NamespaceManager(RDFLibGraph())
    manager.bind("ex", EX)
    assert term.n3(manager).startswith("<<( ex:s ex:p ")
    # A plain RDFLib graph accepts the term as an ordinary node.
    plain = RDFLibGraph()
    plain.add((S, P, term))
    assert plain.value(S, P) == term


def test_directional_literals_distinguish_their_direction():
    rtl = DirectionalLiteral("x", "ar", BaseDirection.RTL)
    ltr = DirectionalLiteral("x", "ar", "ltr")
    plain = Literal("x", lang="ar")
    assert rtl != ltr and rtl != plain and plain != rtl
    assert not (rtl == plain) and rtl == DirectionalLiteral("x", "ar", "rtl")
    assert len({rtl, ltr, plain}) == 3
    assert rtl.eq(DirectionalLiteral("x", "ar", "rtl")) and rtl.neq(ltr)
    assert rtl.datatype is None and rtl.language == "ar" and rtl.turbo_kind == "literal-rtl"
    assert rtl.n3() == '"x"@ar--rtl'
    assert pickle.loads(pickle.dumps(rtl)) == rtl
    assert repr(rtl) == "rdflib_turbo.DirectionalLiteral('x', lang='ar', direction='rtl')"
    with pytest.raises(ValueError, match="language tag"):
        DirectionalLiteral("x", None, "rtl")
    with pytest.raises(ValueError):
        DirectionalLiteral("x", "ar", "up")


def test_canonical_form_relabels_blank_nodes_inside_triple_terms():
    one = rdflib_turbo.Graph().parse(
        data='<urn:s> <urn:p> <<( _:a <urn:q> "v" )>> .\n', format="nt"
    )
    two = rdflib_turbo.Graph().parse(
        data='<urn:s> <urn:p> <<( _:z <urn:q> "v" )>> .\n', format="nt"
    )
    assert one.canonicalize() == two.canonicalize()
    assert '<<( _:c14n0 <urn:q> "v" )>>' in one.canonicalize()
    assert one.isomorphic(two)


def test_rdf12_names_are_exported_from_the_package():
    for name in ("TripleTerm", "DirectionalLiteral", "BaseDirection", "MAX_TRIPLE_TERM_DEPTH"):
        assert name in rdflib_turbo.__all__
        assert getattr(rdflib_turbo, name) is not None
    assert issubclass(UnrepresentableTermError, NotImplementedError)
    assert issubclass(TripleTermNestingError, ValueError)


def test_every_literal_form_crosses_inside_triple_terms_and_as_bindings():
    graph = rdflib_turbo.Graph()
    xsd_string = URIRef("http://www.w3.org/2001/XMLSchema#string")
    objects = [
        Literal("plain"),
        Literal("tagged", lang="fr"),
        Literal("typed", datatype=xsd_string),
        DirectionalLiteral("dir", "ar", "rtl"),
    ]
    for value in objects:
        graph.add((S, P, TripleTerm(S, P, value)))
        graph.add((S, R, value))
    assert set(graph.objects(S, P)) == {TripleTerm(S, P, value) for value in objects}
    directional = objects[-1]
    assert list(graph.subjects(R, directional)) == [S]
    assert list(graph.subjects(R, Literal("dir", lang="ar"))) == []
    bound = graph.query("ASK { ?s ?p ?o }", initBindings={"o": directional})
    assert bound.askAnswer


def test_persistent_stores_keep_interned_triple_terms_across_reopen(tmp_path):
    document = '<urn:s> <urn:p> <<( _:b <urn:q> <<( <urn:a> <urn:b> "x"@ar--rtl )>> )>> .\n'
    store = rdflib_turbo.Store(tmp_path / "db")
    store.parse(data=document, format="nt")
    store.close()
    reopened = rdflib_turbo.Store(tmp_path / "db")
    rows = reopened.query("SELECT ?x WHERE { ?s ?p ?o BIND(OBJECT(OBJECT(?o)) AS ?x) }")
    assert [row[0] for row in rows] == [DirectionalLiteral("x", "ar", "rtl")]
    reopened.close()
