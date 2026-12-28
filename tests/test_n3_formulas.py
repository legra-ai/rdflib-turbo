"""N3 formulas and variables, compared with RDFLib (ADR 0094)."""

import copy
import pickle
import random
import threading
from io import BytesIO
from types import SimpleNamespace

import pytest
import rdflib.compare
from rdflib import RDF, BNode, Literal, Namespace, URIRef, Variable
from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph
from rdflib.graph import QuotedGraph
from rdflib.term import Identifier
from rdflib_turbo import Dataset, Graph, Store, TripleTerm, _formulas, _native, compare
from rdflib_turbo._facts import facts_of
from rdflib_turbo._formulas import FormulaGraphError, FormulaOwner, holds_formulas
from rdflib_turbo._native import FormulaDocumentError

E = Namespace("urn:e:")
ALL = (None, None, None)
FORMULA = "@prefix : <urn:e:> . :a :says { :x :y :z } ."
DOCUMENT = """@prefix : <urn:e:> .
:k :l :m . :a :says { :x :y :z . { :n :n :n } :q ?v } .
{ ?x :p ?y } => { ?y :q ?x } . ?z :b :c .
"""
PAIRS = ((RDFLibGraph, Graph), (RDFLibDataset, Dataset))


def shown(term, statements=False):
    """A term without the names that each parse makes up."""
    if isinstance(term, QuotedGraph):
        return "{" + " . ".join(rows(term)) + "}"
    if isinstance(term, RDFLibGraph):
        return shown(term.identifier)
    if term is None or isinstance(term, BNode):
        return type(term).__name__
    return f"{type(term).__name__}:{term}"


def rows(statements):
    return sorted(" ".join(map(shown, statement)) for statement in statements)


def read(kind, text=DOCUMENT, **options):
    graph = kind(**options)
    graph.parse(data=text, format="n3")
    return graph


def both(operation, text=DOCUMENT, kinds=PAIRS[0]):
    """What an operation gives with RDFLib and with rdflib-turbo."""
    return [operation(read(kind, text)) for kind in kinds]


def same(operation, text=DOCUMENT, kinds=PAIRS[0]):
    expected, found = both(operation, text, kinds)
    assert found == expected
    return found


# Reading


SCOPES = {
    "one label in two formulas": "_:x :p { _:x :q _:x . _:x :r { _:x :s _:y } } . _:x :t _:y .",
    "anonymous nodes": "[] :p { [ :q [] ] :r (1 [ :s 2 ]) } .",
    "lists of formulas": ":a :p ( { :x :y :z } {} 1 ) . ( { ?x :q ?x } ) :p :b .",
    "empty formulas": ":a :p {} . {} => {} . {} :p {} .",
    "formulas as every term": "{ :a :b :c } { :d :e :f } { :g :h :i } .",
    "rule": "{ ?x :parent ?y . ?y :brother ?z } => { ?x :uncle ?z } .",
    "reversed rule": "{ ?x :p ?y } <= { ?y :q ?x } . :a <= :b .",
    "one statement": ":a :says { :x :y :z } .",
    "nested": ":a :says { :b :says { :x :y :z } } .",
    "names only": "{ :a :b :c } => { :d :e :f } . :a => :b .",
    "deep": ":a :p { :b :p { :c :p { ?x :p { ?x :p _:x } } } } .",
    "forAll": "@forAll :x . :x :p { :x :q :y } . :y :p :x .",
    "forAll with a hash": "@prefix h: <urn:h#> . @forAll h:x, h:y . h:x :p { h:y :q h:x } .",
    "forAll in a formula": ":x :p { @forAll :x . :x :q :y } .",
    "forSome": "@forSome :x . :x :p { :x :q :y } , :x .",
    "forSome in a formula": ":x :p { @forSome :x . :x :q { :x :q :y } } .",
    "keywords": "@keywords a, is, of . s p { s a T } . o is p of s .",
    "literals": ':a :p { "l" :q "x"@en, 1, 2.5, true, "d"^^:dt . :s "l" :o } .',
    "paths": ":a!:b^:c :p { :d!:e :q :f } . :x = { :y = :z } .",
    "variable everywhere": "?a ?b ?c . { ?a ?b ?c } ?d ( ?e ) .",
    "prefix in a formula": ":a :p { @prefix q: <urn:q:> . q:x q:y q:z } . q:a :p :b .",
}


def structure(graph):
    """Statements with the blank nodes and formulas that they share."""
    # bounded: the nodes of one small test document.
    names = {}

    def name(term):
        if isinstance(term, QuotedGraph):
            return "{" + " . ".join(sorted(map(statement, term))) + "}"
        if isinstance(term, BNode):
            uses = sorted(
                (position, type(row[1]).__name__, str(row[1]))
                for scope in scopes(graph)
                for row in scope
                for position in range(3)
                if row[position] == term and not isinstance(row[1], (QuotedGraph, BNode))
            )
            return names.setdefault(term, f"_:{uses}")
        return shown(term)

    def statement(triple):
        return " ".join(map(name, triple))

    return sorted(map(statement, graph))


def scopes(graph):
    yield graph
    for triple in graph:
        for term in triple:
            if isinstance(term, QuotedGraph):
                yield from scopes(term)


@pytest.mark.parametrize("name", SCOPES)
def test_terms_and_scopes_are_those_of_rdflib(name):
    text = "@prefix : <urn:e:> .\n" + SCOPES[name]
    found = same(structure, text)
    assert found
    assert same(lambda graph: rows(graph.quads()), text, PAIRS[1])
    assert same(lambda graph: rows(graph.triples(ALL)), text, PAIRS[1])


def generated(seed):
    """A document with formulas, variables, lists and blank nodes at random."""
    chance = random.Random(seed)

    def term(depth, position):
        kinds = ["name", "name", "variable"]
        if position != 1:
            kinds += ["label", "anonymous", "list"] + ["formula"] * (2 * (depth < 3))
        if position == 2:
            kinds.append("literal")
        match chance.choice(kinds):
            case "name":
                return f":n{chance.randrange(4)}"
            case "variable":
                return f"?v{chance.randrange(3)}"
            case "label":
                return f"_:b{chance.randrange(3)}"
            case "anonymous":
                return f"[ :in {term(3, 2)} ]"
            case "list":
                return "( " + " ".join(term(3, 0) for _ in range(chance.randrange(3))) + " )"
            case "literal":
                return chance.choice(("1", '"t"@en', '"u"', "2.5", "true"))
        return "{ " + statements(depth + 1, chance.randrange(4)) + " }"

    def statements(depth, count):
        return " . ".join(" ".join(term(depth, at) for at in range(3)) for _ in range(count))

    return "@prefix : <urn:e:> .\n" + statements(0, 6) + " ."


@pytest.mark.parametrize("seed", range(60))
def test_generated_documents_read_and_write_as_in_rdflib(seed):
    text = generated(seed)
    expected, found = both(structure, text)
    assert found == expected
    written = read(Graph, text).serialize(format="n3")
    # RDFLib can write a part of a list twice, so its own output is no reference.
    assert structure(read(Graph, written)) == expected
    assert structure(read(RDFLibGraph, written)) == expected


def lists_in_a_formula(seed):
    """Lists that can be shared, incomplete, circular or in one another, in and out of a formula."""
    chance = random.Random(seed)
    name = URIRef("urn:e:p")
    document = Graph()
    formula = QuotedGraph(document.store, BNode())
    document.add((URIRef("urn:e:a"), name, formula))
    for graph in (document, formula):
        # The names of the blank nodes decide the order in which RDFLib writes them.
        cells = [BNode(f"b{chance.getrandbits(32):x}") for _ in range(6)]
        for at, cell in enumerate(cells):
            rest = chance.choice(
                (RDF.nil, *cells[at + 1 :], *cells[at + 1 :], chance.choice(cells))
            )
            graph.add((cell, RDF.rest, rest))
            if chance.random() < 0.9:
                item = chance.choice((Literal("1"), Literal(2), name, *cells))
                graph.add((cell, RDF.first, item))
            if chance.random() < 0.1:
                graph.add((cell, name, Literal("more")))
        for _ in range(chance.randrange(4)):
            graph.add((BNode(), name, chance.choice(cells)))
    return document


@pytest.mark.parametrize("seed", range(200))
def test_lists_in_formulas_read_back_unchanged(seed):
    graph = lists_in_a_formula(seed)
    again = read(Graph, graph.serialize(format="n3"))
    formula, copy = (next(g.objects(URIRef("urn:e:a"))) for g in (graph, again))
    assert len(again) == len(graph)
    assert rdflib.compare.isomorphic(plain(formula), plain(copy))
    for whole in (graph, again):
        whole.remove((URIRef("urn:e:a"), None, None))
    assert rdflib.compare.isomorphic(plain(graph), plain(again))


def plain(graph):
    copy = RDFLibGraph()
    for row in graph:
        copy.add(row)
    return copy


def test_a_written_literal_keeps_its_text():
    # RDFLib turns 1e3 into 1000.0 while it reads N3. We keep it.
    formula = next(read(Graph, "<urn:a> <urn:b> { <urn:c> <urn:d> 1e3 } .").objects())
    assert [str(value) for value in formula.objects()] == ["1e3"]


def test_rdf12_terms_can_be_in_a_formula():
    text = "<urn:a> <urn:b> { <urn:c> <urn:d> <<( <urn:s> <urn:p> 'x'@ar--rtl )>> } ."
    formula = next(read(Graph, text).objects())
    assert [type(value) for value in formula.objects()] == [TripleTerm]


# What moves a store


def test_documents_without_formulas_stay_native():
    text = """@prefix : <urn:e:> . @forSome :x . @keywords a .
    "literal" :p :x . :s "literal" (1 [ :q :r ]) . :s _:p :o . :a => :b . :a!:b = :c ."""
    for _, kind in PAIRS:
        graph = read(kind, text)
        assert not holds_formulas(graph)
        assert len(graph) == 11


@pytest.mark.parametrize("kind", (Graph, Dataset))
@pytest.mark.parametrize(
    "statement",
    [
        (Variable("x"), E.p, E.o),
        (E.s, Variable("p"), E.o),
        (E.s, E.p, Variable("o")),
        (E.s, E.p, RDFLibGraph()),
    ],
    ids=("subject", "predicate", "object", "graph"),
)
def test_adding_a_term_moves_the_store(kind, statement):
    graph = kind()
    graph.add((E.s, E.p, Literal("1e3", datatype=E.dt)))
    store = graph.store
    graph.add(statement)
    assert graph.store is store and holds_formulas(graph)
    assert statement in graph and (E.s, E.p, Literal("1e3", datatype=E.dt)) in graph
    assert len(graph) == 2
    graph.remove(statement)
    assert len(graph) == 1
    # Nothing moves back.
    assert holds_formulas(graph)


def test_a_formula_made_on_the_store_keeps_its_statements_apart():
    graph = Graph()
    graph.add((E.s, E.p, E.o))
    graph.bind("zz", E.zz)
    formula = QuotedGraph(graph.store, BNode())
    formula.add((E.i, E.i, E.i))
    graph.add((E.s, E.says, formula))
    assert len(graph) == 2 and len(formula) == 1
    assert (E.i, E.i, E.i) not in graph
    assert dict(graph.namespaces())["zz"] == URIRef("urn:e:zz")
    assert [len(value) for value in graph.objects(E.s, E.says)] == [1]


def test_native_reads_find_no_formula_terms():
    graph = Graph()
    graph.add((E.s, E.p, E.o))
    dataset = Dataset(graph.store.backend, default_union=True)
    absent = QuotedGraph(RDFLibGraph().store, BNode())
    for term in (Variable("x"), absent):
        for pattern in ((term, None, None), (None, term, None), (None, None, term)):
            for source in (graph, dataset):
                assert list(source.triples(pattern)) == []
                assert pattern not in source
                source.remove(pattern)
            assert list(dataset.quads((*pattern, None))) == []
            assert list(graph.store.triples(pattern, graph)) == []
        assert (term, E.p, E.o) not in graph
        assert list(graph.objects(term)) == []
    with graph.transaction() as staged:
        assert list(staged.triples((Variable("x"), None, None))) == []
    assert not holds_formulas(graph) and len(graph) == 1
    for unknown in (object(), 3):
        with pytest.raises((TypeError, AssertionError, AttributeError)):
            graph.add((E.s, E.p, unknown))
        with pytest.raises((TypeError, AttributeError)):
            graph.remove((E.s, E.p, unknown))
        with pytest.raises((TypeError, AttributeError)):
            (E.s, E.p, unknown) in graph
    assert not holds_formulas(graph)


def test_all_graphs_of_a_store_move_together():
    backend = Store()
    graph = Graph(backend, identifier=E.g, bind_namespaces="none")
    dataset = Dataset(backend)
    other = Graph(backend)
    dataset.graph(E.empty)
    graph.add((E.s, E.p, E.o))
    graph.add((E.s, E.p, E.second))
    dataset.add((E.s, E.p, E.default))
    graph.bind("zz", E.zz)
    store, before = graph.store, iter(graph)
    first = next(before)
    graph.parse(data=FORMULA, format="n3")
    assert graph.store is store
    assert all(map(holds_formulas, (graph, dataset, other)))
    assert backend is graph.store.backend and isinstance(backend, FormulaOwner)
    assert (len(graph), len(dataset)) == (3, 4)
    # An open iterator keeps what it saw.
    assert {first, *before} == {(E.s, E.p, E.o), (E.s, E.p, E.second)}
    names = {context.identifier for context in dataset.graphs()}
    assert {E.empty, E.g} < names
    assert dict(graph.namespaces())["zz"] == URIRef("urn:e:zz")
    # A new view of the same store sees the same statements.
    assert len(Graph(backend, identifier=E.g)) == len(Graph(graph.store, E.g)) == 3
    assert len(Dataset(backend)) == len(Dataset(graph.store)) == 4


def test_each_store_object_keeps_its_name_for_the_default_graph():
    graph = Graph(identifier=E.g)
    graph.add((E.s, E.p, E.o))
    dataset = Dataset(graph.store.backend)
    graph.parse(data=FORMULA, format="n3")
    assert rows(dataset) == rows((*row, dataset.default_graph.identifier) for row in graph)
    assert len(dataset.default_graph) == 2
    dataset.add((E.s, E.p, E.new))
    assert (E.s, E.p, E.new) in graph
    dataset.remove((E.s, E.p, E.new))
    assert (E.s, E.p, E.new) not in graph
    default = dataset.default_graph.identifier
    assert default in {context.identifier for context in dataset.graphs()}
    named = Graph(dataset.store, E.other)
    named.add((E.s, E.p, E.o))
    assert rows(named) == rows([(E.s, E.p, E.o)]) and len(graph) == 2
    named.remove(ALL)
    with pytest.raises(FormulaGraphError, match="A second graph with the name"):
        dataset.graph(E.g).add((E.s, E.p, E.o))
    # To this store object the name is that of a graph it does not have.
    unknown = Graph(dataset.store, E.g)
    unknown.remove(ALL)
    assert len(unknown) == 0 and list(unknown) == []
    dataset.store.remove_graph(unknown)
    assert len(graph) == 2


def test_graphs_can_be_added_and_removed_after_the_move():
    def operation(dataset):
        dataset.graph(E.one).add((E.s, E.p, E.o))
        dataset.graph(E.two)
        dataset.remove_graph(E.one)
        return sorted(shown(context) for context in dataset.graphs())

    same(operation, kinds=PAIRS[1])


# Errors change nothing


@pytest.mark.parametrize("moved", (False, True))
@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_a_document_with_an_error_changes_nothing(kind, moved):
    graph = kind()
    graph.add((E.s, E.p, E.o))
    if moved:
        graph.parse(data=FORMULA, format="n3")
    before, namespaces = rows(graph), list(graph.namespaces())
    for text in (
        FORMULA + " :broken { :a :b ",
        FORMULA + "@prefix q: <urn:q> . { <urn:a> <urn:b> } .",
    ):
        with pytest.raises(ValueError, match="Parser error"):
            graph.parse(data=text, format="n3")
    with pytest.raises(ValueError, match="Parser error"):
        graph.parse(data="@prefix r: <urn:r> . <urn:q> <urn:q> <urn:q> . <urn:a>", format="turtle")
    assert rows(graph) == before
    assert list(graph.namespaces()) == namespaces
    assert holds_formulas(graph) is moved


def test_transactions_refuse_formulas_and_change_nothing():
    graph = Graph()
    graph.add((E.s, E.p, E.o))
    with pytest.raises(FormulaGraphError, match="An explicit transaction"):
        with graph.transaction() as staged:
            staged.parse(data=FORMULA, format="n3")
    with pytest.raises(FormulaGraphError, match="An explicit transaction"):
        with graph.transaction() as staged:
            staged.add((Variable("x"), E.p, E.o))
    with graph.transaction() as staged:
        staged.add((E.s, E.p, E.staged))
        with pytest.raises(RuntimeError, match="active transaction"):
            graph.parse(data=FORMULA, format="n3")
    assert not holds_formulas(graph) and len(graph) == 2
    graph.parse(data=FORMULA, format="n3")
    with pytest.raises(FormulaGraphError):
        with graph.transaction():
            pass


def test_a_persistent_store_never_moves(tmp_path):
    with Store(tmp_path / "store") as store:
        graph = Graph(store)
        graph.add((E.s, E.p, E.o))
        with pytest.raises(FormulaGraphError, match="A persistent Store"):
            graph.parse(data=FORMULA, format="n3")
        assert len(graph) == 1


def test_what_only_the_native_store_has_raises():
    graph = read(Graph)
    backend = graph.store.backend
    for operation in (
        graph.infer,
        graph.canonicalize,
        lambda: backend.query("ASK { ?s ?p ?o }"),
        lambda: backend.update("DELETE WHERE { ?s ?p ?o }"),
        lambda: backend.transaction(),
        lambda: backend.parse(data=FORMULA, format="n3"),
        lambda: len(backend),
        lambda: Dataset.from_rdflib(graph),
    ):
        with pytest.raises(FormulaGraphError):
            operation()
    assert issubclass(FormulaGraphError, NotImplementedError)
    with pytest.raises(FormulaDocumentError, match="need a Graph or a Dataset"):
        Store().parse(data=FORMULA, format="n3")


def test_the_profile_of_a_moved_store_is_checked(monkeypatch):
    graph = read(Graph)
    assert graph.conformance.canonical == Graph().conformance.canonical
    assert graph.query("ASK { ?s ?p ?o }", conformance="current").askAnswer
    graph.update("DELETE WHERE { ?s ?p ?o }", conformance="current")
    dataset = Dataset(graph.store, conformance="current")
    assert dataset.query("ASK { }", conformance="current").askAnswer
    dataset.update("INSERT DATA { <urn:a> <urn:b> <urn:c> }", conformance="current")
    assert (URIRef("urn:a"), URIRef("urn:b"), URIRef("urn:c")) in dataset.default_graph
    Graph(graph.store.backend, conformance="current")
    with pytest.raises(NotImplementedError, match="supported alternative: current"):
        graph.query("ASK { }", conformance="rdf=1.1")
    # Today there is one profile. A second one must not be mixed with it.
    other = SimpleNamespace(canonical="other")
    monkeypatch.setattr(_formulas, "resolve_conformance", lambda _: other)
    with pytest.raises(ValueError, match="This graph was created with 'current'"):
        graph.query("ASK { }", conformance="other")


@pytest.mark.parametrize("formulas", (False, True))
def test_a_dataset_takes_statements_that_name_their_graph(formulas):
    dataset = read(Dataset) if formulas else Dataset()
    dataset += [(E.s, E.p, E.o, dataset.graph(E.named))]
    assert holds_formulas(dataset) is formulas
    assert rows(dataset.graph(E.named)) == rows([(E.s, E.p, E.o)])


# Everything else is RDFLib's


@pytest.mark.parametrize("kinds", PAIRS, ids=("graph", "dataset"))
@pytest.mark.parametrize(
    "query",
    [
        "SELECT ?s ?p ?o { ?s ?p ?o }",
        "SELECT ?o { <urn:e:a> ?p ?o }",
        "SELECT (COUNT(*) AS ?n) { ?s ?p ?o }",
        "SELECT ?x { <urn:e:x> ?p ?x }",
    ],
)
def test_sparql_gives_what_rdflib_gives(kinds, query):
    same(lambda graph: rows(graph.query(query)), kinds=kinds)


@pytest.mark.parametrize("kinds", PAIRS, ids=("graph", "dataset"))
def test_sparql_update_gives_what_rdflib_gives(kinds):
    def operation(graph):
        graph.update("DELETE { ?s <urn:e:l> ?o } INSERT { ?s <urn:e:new> ?o } WHERE { ?s ?p ?o }")
        return rows(graph)

    same(operation, kinds=kinds)


def test_a_query_for_named_graphs_finds_formulas():
    # RDFLib refuses it for a Graph, moved or not.
    same(
        lambda graph: rows(graph.query("SELECT ?g ?s ?p ?o { GRAPH ?g { ?s ?p ?o } }")),
        kinds=PAIRS[1],
    )
    with pytest.raises(Exception, match="requiring a dataset"):
        list(read(Graph).query("SELECT * { GRAPH ?g { ?s ?p ?o } }"))


def test_a_dataset_keeps_formulas_out_of_its_quads():
    for options in ({}, {"default_union": True}):
        expected, found = (read(kind, **options) for kind in PAIRS[1])
        assert rows(found.quads()) == rows(expected.quads())
        assert rows(found.triples(ALL)) == rows(expected.triples(ALL))
        assert len(found) == len(expected)
        assert (E.x, E.y, E.z) not in found
        assert sorted(map(shown, found.graphs())) == sorted(map(shown, expected.graphs()))
        contexts = sorted(map(shown, found.contexts((E.x, E.y, E.z))))
        assert contexts == sorted(map(shown, expected.contexts((E.x, E.y, E.z))))


@pytest.mark.parametrize(
    "operation",
    [
        lambda a, b: a + b,
        lambda a, b: b + a,
        lambda a, b: a - b,
        lambda a, b: b - a,
        lambda a, b: a * b,
        lambda a, b: a ^ b,
        lambda a, b: a.__iadd__(b),
        lambda a, b: b.__iadd__(a),
        lambda a, b: a.__isub__(b),
        lambda a, b: a.cbd(E.a),
        lambda a, b: a.skolemize(),
    ],
)
def test_set_operations_give_what_rdflib_gives(operation):
    def result(graph):
        other = type(graph)()
        other.parse(data="<urn:e:k> <urn:e:l> <urn:e:m> . <urn:e:k> <urn:e:n> 1 .", format="turtle")
        return rows(operation(graph, other))

    same(result)


def test_every_writer_gives_what_rdflib_gives():
    def written(graph, name):
        try:
            text = graph.serialize(format=name)
        except Exception as error:
            return type(error).__name__
        return sorted(len(line.split()) for line in text.splitlines())

    for kinds in PAIRS:
        for name in ("turtle", "nt", "nt11", "xml", "json-ld", "trig", "nquads", "trix", "hext"):
            assert same(lambda graph, name=name: written(graph, name), kinds=kinds)


def test_n3_output_reads_back():
    graph = read(Graph)
    graph.bind("1", "urn:one:")
    formula = QuotedGraph(graph.store, BNode())
    formula.add((URIRef("urn:one:a"), URIRef("urn:e:µm"), URIRef("urn:e:fine")))
    graph.add((E.outer, URIRef("urn:one:b"), formula))
    text = graph.serialize(format="n3")
    # Names that N3 forbids are full IRIs, inside a formula too.
    assert "<urn:one:a> <urn:e:µm> :fine" in text and "1:" not in text
    assert structure(read(Graph, text)) == structure(graph) == structure(read(RDFLibGraph, text))


def test_a_moved_graph_reads_other_formats():
    for kind in (Graph, Dataset):
        graph = read(kind, FORMULA)
        graph.bind("e", E.n)
        graph.parse(
            data="@prefix q: <urn:q:> . q:a q:b 1e3, 'x'@en--ltr, <<( q:a q:b q:c )>> .",
            format="turtle",
        )
        graph.parse(
            data="<urn:g> { <urn:1> <urn:2> <urn:3> } <urn:4> <urn:5> <urn:6> .", format="trig"
        )
        graph.parse(data=FORMULA, format="n3")
        assert len(graph) == (7 if kind is Dataset else 6)
        assert {"", "q", "e"} <= {prefix for prefix, _ in graph.namespaces()}
        assert "1e3" in set(map(str, graph.objects(URIRef("urn:q:a"))))
        assert len(Graph(graph.store, URIRef("urn:g"))) == 1


@pytest.mark.parametrize("encoding", ["utf-16", "iso-8859-1"])
@pytest.mark.parametrize("wrap", [bytes, BytesIO])
@pytest.mark.parametrize("kind", [Graph, Dataset])
def test_a_moved_graph_reads_rdfxml_in_its_encoding(kind, wrap, encoding):
    document = (
        f'<?xml version="1.0" encoding="{encoding}"?>'
        '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">'
        '<rdf:Description rdf:about="urn:e:s"><e:p>é</e:p></rdf:Description></rdf:RDF>'
    ).encode(encoding)
    graph = read(kind, FORMULA)
    graph.parse(wrap(document), format="xml")
    assert holds_formulas(graph)
    assert graph.value(E.s, E.p) == Literal("é")


def test_a_warning_of_a_document_is_logged_after_the_move(caplog):
    graph = read(Graph, FORMULA)
    graph.parse(data='{"@context": {"t": "x"}, "@id": "urn:s", "t": 1}', format="json-ld")
    assert len(caplog.records) == 1


@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_copies_are_independent(kind):
    graph = read(kind)
    copies = [graph.copy(), copy.deepcopy(graph), pickle.loads(pickle.dumps(graph))]
    if kind is Dataset:
        graph.graph(E.named).add((E.s, E.p, E.o))
        copies.append(graph.copy())
        assert len(copies[-1].graph(E.named)) == 1
        copies.append(graph.to_rdflib())
        graph.remove_graph(E.named)
        for found in copies[-2:]:
            found.remove_graph(found.graph(E.named))
    expected = rows(graph)
    for found in copies:
        assert rows(found) == expected
        assert dict(found.namespaces())[""] == URIRef("urn:e:")
        formula = next(found.objects(E.a, E.says))
        formula.add((E.n, E.n, E.n))
        found.add((E.n, E.n, E.n))
    assert rows(graph) == expected
    # A copy of a graph whose formula is gone does not move.
    graph.remove(ALL)
    graph.add((E.s, E.p, E.o))
    fresh = Dataset().addN(graph.quads()) if kind is Dataset else graph.copy()
    assert holds_formulas(graph) and not holds_formulas(fresh)
    assert rows(fresh) == rows(graph)


def test_comparison_is_rdflibs():
    for kind in PAIRS[0]:
        graph, other = read(kind), read(kind)
        plain = Graph()
        assert compare.isomorphic(graph, graph) is rdflib.compare.isomorphic(graph, graph)
        assert compare.isomorphic(graph, other) is rdflib.compare.isomorphic(graph, other)
        assert compare.isomorphic(plain, graph) is False
        assert len(compare.to_canonical_graph(graph)) == len(graph)
        shared, first, second = compare.graph_diff(graph, graph)
        assert (len(shared), len(first), len(second)) == (len(graph), 0, 0)
        assert plain.isomorphic(graph) is RDFLibGraph().isomorphic(graph)
    assert read(Graph).isomorphic(read(Graph)) is both(lambda g: g.isomorphic(read(type(g))))[0]
    # An unknown kind of term is an error, as without formulas.
    unusable = RDFLibGraph()
    unusable.add((E.s, E.p, Identifier("urn:e:o")))
    with pytest.raises(TypeError, match="Unsupported RDF term"):
        compare.isomorphic(unusable, unusable)


def test_only_the_holder_of_the_writer_retires_a_store():
    native = Store()._native
    with pytest.raises(RuntimeError, match="needs its writer"):
        native._retire()


def test_a_closed_store_is_empty():
    graph = read(Graph)
    graph.store.close()
    assert len(graph) == 0


def test_writers_in_other_threads_lose_nothing():
    graph = Graph()
    start = threading.Barrier(5)

    def write(name):
        start.wait()
        for number in range(200):
            # While the move holds the store, other writers get an error and try again.
            while True:
                try:
                    graph.add((E[f"{name}-{number}"], E.p, E.o))
                    break
                except RuntimeError as error:
                    assert "active transaction" in str(error) or "closed" in str(error)

    writers = [threading.Thread(target=write, args=(name,)) for name in range(4)]
    for writer in writers:
        writer.start()
    start.wait()
    graph.add((Variable("x"), E.p, E.o))
    for writer in writers:
        writer.join()
    assert len(graph) == 801


def test_the_shacl_engine_reads_the_facts_of_an_n3_text():
    text = """@prefix : <urn:e:> . :a :says { :x :y ?z . "l" :q { } } . { ?x :p :o } => { } ."""
    quads, prefixes = _native.shacl.parse_rdf(text, "n3", None)
    lines = quads.splitlines()
    assert len(lines) == 2 and prefixes == [("", "urn:e:")]
    assert lines[0].startswith("<urn:e:a> <urn:e:says> _:")
    assert lines[1].startswith("_:") and "log#implies> _:" in lines[1]
    with pytest.raises(ValueError, match="need a Graph or a Dataset"):
        _native.shacl.parse_rdf("?x <urn:p> <urn:o> .", "n3", None)


@pytest.mark.parametrize("dataset", (False, True))
def test_facts_have_a_blank_node_for_each_formula_and_variable(dataset):
    graph = Dataset(default_union=True) if dataset else Graph(identifier=URIRef("urn:g"))
    assert facts_of(graph) is None
    graph.parse(
        data="@prefix : <urn:e:> . :a :says { :x :y ?z } ; :v ?z, 1 . :b :is ?z .", format="n3"
    )
    if dataset:
        graph.graph(URIRef("urn:named")).add((URIRef("urn:s"), URIRef("urn:p"), Literal(1)))
    before = set(graph)
    facts = facts_of(graph)
    says = facts.graph.value(URIRef("urn:e:a"), URIRef("urn:e:says"))
    variable = facts.graph.value(URIRef("urn:e:b"), URIRef("urn:e:is"))
    assert type(says) is type(variable) is BNode and says != variable
    assert (URIRef("urn:e:a"), URIRef("urn:e:v"), variable) in facts.graph
    assert (None, URIRef("urn:e:y"), None) not in facts.graph
    assert len(list(facts.graph)) == len(before)
    assert dict(facts.graph.namespaces())[""] == URIRef("urn:e:")
    facts.write_back()
    assert set(graph) == before
    facts.graph.add((says, URIRef("urn:e:new"), variable))
    facts.write_back()
    ((formula, _, name),) = graph.triples((None, URIRef("urn:e:new"), None))
    assert isinstance(formula, QuotedGraph) and name == Variable("z")
