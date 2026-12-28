"""Documents for RDFLib's own parsers, on graphs with N3 formulas (ADRs 0093 and 0094)."""

import pickle
from io import BytesIO

import pytest
from rdflib import BNode, Literal, URIRef, Variable, plugin
from rdflib.graph import Dataset as ReferenceDataset
from rdflib.graph import Graph as ReferenceGraph
from rdflib.graph import QuotedGraph
from rdflib.parser import Parser
from rdflib_turbo import Dataset, Graph

EX = "urn:ex:"
S, P, G = (URIRef(EX + name) for name in ("s", "p", "g"))
FORMULA = (
    "@prefix : <urn:e:> . :a :says { :moon :madeOf :cheese . :x :y { :b :c ?v } } . :l :m :n ."
)
OLD = (URIRef("urn:old"), P, Literal("o"))
PATCH = f"""TX .
PA ex <{EX}> .
A <{S}> <{P}> "new" .
A <{S}> <{P}> "named" <{G}> .
D <{OLD[0]}> <{P}> "o" .
D <{OLD[0]}> <{P}> "o" <{G}> .
D <urn:e:l> <urn:e:m> <urn:e:n> .
D <urn:not> <urn:there> <urn:yet> .
A <urn:short> <{P}> "x" .
D <urn:short> <{P}> "x" .
TC .
"""
TRIX = f"""<TriX xmlns="http://www.w3.org/2004/03/trix/trix-1/"><graph><uri>{G}</uri>
<triple><uri>{S}</uri><uri>{P}</uri><plainLiteral>new</plainLiteral></triple></graph></TriX>"""
HEXT = f'["{S}", "{P}", "new", "http://www.w3.org/2001/XMLSchema#string", "", "{G}"]\n'
DOCUMENTS = {"patch": PATCH, "trix": TRIX, "hext": HEXT}


def shape(term, names):
    """A term without the names of formulas and blank nodes, which are new in each graph."""
    if isinstance(term, QuotedGraph):
        return "{", tuple(sorted(tuple(shape(t, names) for t in triple) for triple in term))
    return "_" if isinstance(term, BNode) else term.n3()


def content(graph):
    if not isinstance(graph, ReferenceDataset):
        return sorted(repr([shape(term, None) for term in triple]) for triple in graph)
    return sorted(repr([shape(t, None) for t in quad if t is not None]) for quad in graph.quads())


def graphs(graph):
    """The names of all graphs and formulas, also of the empty ones."""
    return sorted(str(context.identifier) for context in graph.store.contexts())


def filled(make):
    graph = make()
    graph.parse(data=FORMULA, format="n3")
    graph.add(OLD)
    if isinstance(graph, ReferenceDataset):
        graph.graph(G).add(OLD)
        graph.graph(URIRef("urn:empty"))
    return graph


@pytest.fixture
def register(monkeypatch):
    monkeypatch.setattr(plugin, "_plugins", dict(plugin._plugins))
    return lambda name, parser: plugin.register(name, Parser, __name__, parser.__name__)


PAIRS = [(ReferenceGraph, Graph), (ReferenceDataset, Dataset)]


@pytest.mark.parametrize(
    ("name", "reference", "turbo"),
    [
        (name, *pair)
        for name in DOCUMENTS
        for pair in PAIRS
        # RDFLib empties the default graph for HexTuples, and needs a Dataset for a patch.
        if name != "hext" or pair[1] is Graph
        if name != "patch" or pair[1] is Dataset
    ],
)
def test_a_document_changes_what_it_changes_in_rdflib(name, reference, turbo):
    expected, actual = filled(reference), filled(turbo)
    for graph in (expected, actual):
        assert graph.parse(source=BytesIO(DOCUMENTS[name].encode()), format=name) is graph
    assert content(actual) == content(expected)
    assert dict(actual.namespaces()).get("ex") == dict(expected.namespaces()).get("ex")
    # A formula that stays has its own statements still.
    [(_, _, formula)] = actual.triples((URIRef("urn:e:a"), None, None))
    assert len(formula) == 2


def test_hextuples_keep_the_default_graph():
    dataset = filled(Dataset)
    before = content(dataset)
    dataset.parse(data=HEXT, format="hext")
    assert set(before) < set(content(dataset))
    dataset.remove_graph(dataset.default_graph)
    assert not len(dataset.default_graph)


class HalfWay(Parser):
    """A parser that changes a graph in every way, and then fails."""

    def parse(self, source, sink, **options):
        formula = QuotedGraph(sink.store, BNode())
        formula.add((S, P, Variable("x")))
        sink.add((S, P, formula))
        sink.add(OLD)
        sink.bind("half", URIRef(EX))
        sink.parse(data="@prefix : <urn:n:> . :nested :says { :one :two :three } .", format="n3")
        assert sink.value(URIRef("urn:n:nested"), URIRef("urn:n:says"))
        sink.remove((None, URIRef("urn:e:m"), None))
        if isinstance(sink, ReferenceDataset):
            sink.graph(URIRef("urn:new")).add(OLD)
            sink.remove_graph(URIRef("urn:empty"))
            sink.remove_graph(G)
            sink.remove((None, None, None, None))
        assert OLD not in sink or not isinstance(sink, ReferenceDataset)
        if source.getByteStream().read() != b"good":
            raise LookupError("half way")


@pytest.mark.parametrize("turbo", [Graph, Dataset])
def test_a_document_that_fails_halfway_changes_nothing(turbo, register):
    register("half", HalfWay)
    graph = filled(turbo)
    before = content(graph), graphs(graph), sorted(graph.namespaces())
    with pytest.raises(LookupError):
        graph.parse(data="bad", format="half")
    assert (content(graph), graphs(graph), sorted(graph.namespaces())) == before
    broken = PATCH + "<<<" if turbo is Dataset else TRIX.replace("</TriX>", "<<<")
    with pytest.raises(Exception):
        graph.parse(data=broken, format="patch" if turbo is Dataset else "trix")
    assert (content(graph), graphs(graph), sorted(graph.namespaces())) == before


def test_a_formula_from_a_registered_parser_belongs_to_the_graph(register):
    register("half", HalfWay)
    graph = filled(Graph)
    graph.parse(data="good", format="half")
    formula = graph.value(S, P)
    assert formula.store is graph.store
    assert content(formula) == [repr([S.n3(), P.n3(), "?x"])]
    formula.add((S, P, Literal(1)))
    assert len(graph.value(S, P)) == 2
    assert content(pickle.loads(pickle.dumps(graph))) == content(graph)


class Envelope(Parser):
    """A parser that hands a part of its document to our N3 reader."""

    def parse(self, source, sink, **options):
        sink.add((S, P, Literal("envelope")))
        sink.parse(data=source.getByteStream().read().decode(), format="n3")


@pytest.mark.parametrize("name", ["half", "envelope"])
@pytest.mark.parametrize("turbo", [Graph, Dataset])
def test_a_graph_without_formulas_refuses_those_of_a_registered_parser(turbo, name, register):
    """Its statements are in a transaction of the native store, which has no formulas."""
    register("half", HalfWay)
    register("envelope", Envelope)
    graph = turbo()
    graph.add(OLD)
    with pytest.raises(NotImplementedError, match="A registered parser"):
        graph.parse(data=FORMULA, format=name)
    assert content(graph) == content(turbo().add(OLD))
    # The same graph still takes them from our own reader, and then from the parser.
    graph.parse(data=FORMULA, format="n3")
    graph.parse(data=FORMULA, format="envelope")
    assert graph.value(S, P) == Literal("envelope")
    assert len(list(graph.triples((None, URIRef("urn:e:says"), None)))) == 2
