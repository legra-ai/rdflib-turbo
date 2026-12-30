"""Language tags keep their case, and are compared without it, as in RDFLib (ADR 0097).

The random tests run the same operations on RDFLib and on rdflib-turbo. RDFLib answers a
search by predicate with one spelling for all equal literals, so the tests ask it for
each statement by subject, where it gives the one that was written.
"""

import random

import pytest
import rdflib
import rdflib_turbo
from rdflib import BNode, Literal, URIRef
from rdflib_turbo.compare import isomorphic, to_canonical_graph
from rdflib_turbo.store import Store

# In the order of texts, other tags lie between two spellings of one tag.
TAGS = ("EN-GB", "de", "en-GB", "en-ab", "en-gb")
TAGS += ("sr-Latn-RS-x-Private", "sr-ab", "sr-latn-rs-x-private")
TEXTS = ("x", "a text of more than fifteen bytes")
NODES = tuple(URIRef(f"urn:n:{index}") for index in range(3))
P, Q = URIRef("urn:p:p"), URIRef("urn:p:q")
FORMATS = ("nt", "nquads", "turtle", "longturtle", "trig", "n3", "xml", "pretty-xml", "json-ld")


def literal(choices):
    return Literal(choices.choice(TEXTS), lang=choices.choice(TAGS))


def triple(choices):
    return choices.choice(NODES), choices.choice((P, Q)), literal(choices)


def triples(choices, most=12):
    return [triple(choices) for _ in range(choices.randrange(most))]


def spelled(graph):
    """Each statement with its own spelling, also from RDFLib."""
    return sorted(
        (str(subject), str(predicate), str(value), value.language)
        for subject in set(graph.subjects())
        for predicate, value in graph.predicate_objects(subject)
    )


def folded(rows):
    """Rows of a result without the case of tags."""
    return sorted(
        tuple(
            (str(term), (getattr(term, "language", None) or "").lower(), type(term).__name__)
            for term in row
        )
        for row in rows
    )


def pair(statements):
    found = rdflib.Graph(), rdflib_turbo.Graph()
    for graph in found:
        for statement in statements:
            graph.add(statement)
    return found


def test_the_reference_is_rdflib_alone():
    assert not getattr(rdflib, "__turbo__", False)
    assert rdflib.Graph is not rdflib_turbo.Graph


@pytest.mark.parametrize("seed", range(12))
def test_random_changes_give_the_statements_of_rdflib(seed):
    choices = random.Random(seed)
    expected, found = pair(triples(choices))
    for _ in range(60):
        statement = triple(choices)
        action = choices.randrange(7)
        if action < 3:
            expected.add(statement)
            found.add(statement)
        elif action == 3:
            expected.remove(statement)
            found.remove(statement)
        elif action == 4:
            pattern = tuple(term if choices.random() < 0.6 else None for term in statement)
            if any(pattern):
                expected.remove(pattern)
                found.remove(pattern)
        elif action == 5:
            expected.set(statement)
            found.set(statement)
        else:
            added = triples(choices)
            expected.addN((*row, expected) for row in added)
            found.addN((*row, found) for row in added)
        assert (statement in found) == (statement in expected)
        assert spelled(found) == spelled(expected)
        for bound in range(8):
            pattern = tuple(term if bound >> at & 1 else None for at, term in enumerate(statement))
            assert folded(found.triples(pattern)) == folded(expected.triples(pattern))
            # A search with an object returns that object, as in RDFLib. All others show
            # the spelling of the statement, whatever index they use.
            if bound < 4:
                assert {row[2].language for row in found.triples(pattern)} <= {
                    language for *_, language in spelled(found)
                }, pattern


@pytest.mark.parametrize("seed", range(12))
def test_random_set_operations_give_the_statements_of_rdflib(seed):
    choices = random.Random(seed)
    left, right = pair(triples(choices)), pair(triples(choices))
    for operation in (
        lambda a, b: a + b,
        lambda a, b: a - b,
        lambda a, b: a * b,
        lambda a, b: a ^ b,
    ):
        expected, found = (operation(a, b) for a, b in zip(left, right, strict=True))
        assert folded(found) == folded(expected)
    for a, b in zip(left, right, strict=True):
        a += b
    assert spelled(left[1]) == spelled(left[0])
    for a, b in zip(left, right, strict=True):
        a -= b
    assert spelled(left[1]) == spelled(left[0])


QUERIES = (
    "SELECT ?s ?o { ?s <urn:p:p> ?o }",
    "SELECT ?s ?t { ?s <urn:p:p> ?o . ?t <urn:p:q> ?o }",
    "SELECT ?s ?t { ?s <urn:p:p> ?o . ?t <urn:p:q> ?u FILTER (?o = ?u) }",
    "SELECT ?s ?t { ?s <urn:p:p> ?o . ?t <urn:p:q> ?u FILTER sameTerm(?o, ?u) }",
    "SELECT ?s ?t { ?s <urn:p:p> ?o OPTIONAL { ?t <urn:p:q> ?o } }",
    "SELECT ?s { ?s <urn:p:p> ?o MINUS { ?s <urn:p:q> ?o } }",
    "SELECT ?s { ?s <urn:p:p> ?o FILTER NOT EXISTS { ?s <urn:p:q> ?o } }",
    "SELECT DISTINCT ?o { ?s ?p ?o }",
    "SELECT ?o (COUNT(*) AS ?n) { ?s ?p ?o } GROUP BY ?o",
    "SELECT (COUNT(DISTINCT ?o) AS ?n) { ?s ?p ?o }",
    'SELECT ?s { ?s ?p ?o FILTER langMatches(lang(?o), "en") }',
    'SELECT ?s { ?s ?p ?o FILTER langMatches(lang(?o), "EN-gb") }',
    'SELECT ?s { ?s ?p "x"@en-gb }',
    'SELECT ?s { ?s ?p "x"@EN-gb }',
    'SELECT ?s { VALUES ?o { "x"@EN-gb "x"@DE } ?s ?p ?o }',
    'SELECT ?s { ?s ?p ?o FILTER (?o IN ("x"@EN-gb, "y"@de)) }',
    'SELECT ?s { ?s ?p ?o FILTER (STRLANG("x", "EN-gb") = ?o) }',
    '{ SELECT ?s { ?s ?p "x"@en-gb } } UNION { ?s ?p "x"@DE }',
)


@pytest.mark.parametrize("query", QUERIES)
def test_queries_ignore_the_case_as_rdflib_does(query):
    if query.startswith("{"):
        query = f"SELECT ?s {{ {query} }}"
    for seed in range(12):
        expected, found = pair(triples(random.Random(seed), 20))
        assert folded(found.query(query)) == folded(expected.query(query)), seed


@pytest.mark.parametrize("seed", range(12))
def test_queries_show_the_spelling_of_each_statement(seed):
    choices = random.Random(seed)
    # A search by predicate gives RDFLib's own spelling only if equal literals are
    # spelled alike, so each text has one spelling here.
    tags = {text: choices.choice(TAGS) for text in "abcdef"}
    statements = [(choices.choice(NODES), P, Literal(text, lang=tag)) for text, tag in tags.items()]
    expected, found = pair(statements)
    for query in (
        "SELECT ?s ?o (lang(?o) AS ?l) { ?s ?p ?o }",
        "SELECT DISTINCT (lang(?o) AS ?l) { ?s ?p ?o }",
        "SELECT ?l (COUNT(*) AS ?n) { ?s ?p ?o BIND (lang(?o) AS ?l) } GROUP BY ?l",
        "SELECT (UCASE(?o) AS ?u) (STRLANG(STR(?o), lang(?o)) AS ?v) { ?s ?p ?o }",
        "SELECT ?s { ?s ?p ?o FILTER (lang(?o) = 'en-GB') }",
        "SELECT (CONCAT(?o, ?o) AS ?c) (REPLACE(?o, 'a', 'b') AS ?r) { ?s ?p ?o }",
    ):
        rows = [
            sorted(tuple(term.n3() for term in row) for row in graph.query(query))
            for graph in (expected, found)
        ]
        assert rows[1] == rows[0], query
    constructed = [
        graph.query("CONSTRUCT { ?s <urn:p:q> ?o } WHERE { ?s <urn:p:p> ?o }").graph
        for graph in (expected, found)
    ]
    assert spelled(constructed[1]) == spelled(constructed[0])
    for graph in (expected, found):
        graph.update("INSERT { ?s <urn:p:q> ?o } WHERE { ?s <urn:p:p> ?o }")
        graph.update('INSERT DATA { <urn:n:9> <urn:p:q> "new"@en-Latn-GB }')
        graph.update('DELETE DATA { <urn:n:9> <urn:p:q> "new"@EN-LATN-GB }')
        graph.update('INSERT DATA { <urn:n:9> <urn:p:q> "new"@EN-latn-GB }')
    assert spelled(found) == spelled(expected)


def test_a_query_that_runs_twice_uses_the_spelling_in_its_text():
    graph = rdflib_turbo.Graph()
    graph.add((NODES[0], P, Literal("x")))
    for tag in ("en-GB", "en-gb", "EN-GB", "en-GB"):
        ((value,),) = graph.query(f'SELECT ?v {{ ?s ?p ?o BIND ("x"@{tag} AS ?v) }}')
        assert value.language == tag


@pytest.mark.parametrize("target", FORMATS)
def test_every_format_keeps_the_case(target):
    source = {"longturtle": "turtle", "pretty-xml": "xml"}.get(target, target)
    name = URIRef("urn:g") if target in ("nquads", "trig") else None

    def new(library, statements=()):
        graph = library.Graph() if name is None else library.Dataset()
        content = graph if name is None else graph.graph(name)
        for statement in statements:
            content.add(statement)
        return graph, content

    for seed in range(8):
        statements = triples(random.Random(seed), 20)
        expected = spelled(new(rdflib, statements)[1])
        # Written by one and read by the other, both ways, and by ourselves.
        for writer, reader in (
            (rdflib_turbo, rdflib),
            (rdflib, rdflib_turbo),
            (rdflib_turbo, rdflib_turbo),
        ):
            text = new(writer, statements)[0].serialize(format=target)
            graph, content = new(reader)
            graph.parse(data=text, format=source)
            assert spelled(content) == expected, (writer, reader)


def test_graphs_of_a_dataset_have_their_own_spelling():
    dataset = rdflib_turbo.Dataset()
    first, second = (dataset.graph(URIRef(f"urn:g:{index}")) for index in range(2))
    first.add((NODES[0], P, Literal("x", lang="en-GB")))
    second.add((NODES[0], P, Literal("x", lang="en-gb")))
    dataset.add((NODES[0], P, Literal("x", lang="EN-GB")))
    assert [graph.value(NODES[0], P).language for graph in (first, second)] == ["en-GB", "en-gb"]
    assert dataset.value(NODES[0], P).language == "EN-GB"
    assert {(str(graph), value.language) for _, _, value, graph in dataset.quads() if graph} >= {
        ("urn:g:0", "en-GB"),
        ("urn:g:1", "en-gb"),
    }


def test_a_statement_can_come_back_in_another_spelling():
    graph = rdflib_turbo.Graph()
    old, new = (Literal("x", lang=tag) for tag in ("en-GB", "en-gb"))
    graph.add((NODES[0], P, old))
    graph.add((NODES[1], P, old))
    before = graph.triples((None, P, None))
    assert next(before)[2].language == "en-GB"
    graph.remove((NODES[0], P, new))
    graph.add((NODES[0], P, new))
    # An open iterator still sees the graph as it was.
    assert next(before)[2].language == "en-GB"
    assert spelled(graph) == [
        ("urn:n:0", "urn:p:p", "x", "en-gb"),
        ("urn:n:1", "urn:p:p", "x", "en-GB"),
    ]


def test_canonical_forms_ignore_the_case():
    graphs = []
    for tag in ("en-GB", "en-gb"):
        graph = rdflib_turbo.Graph()
        node = BNode()
        graph.add((node, P, Literal("x", lang=tag)))
        graph.add((node, Q, BNode()))
        graphs.append(graph)
    assert isomorphic(*graphs)
    assert graphs[0].isomorphic(graphs[1])
    first, second = map(to_canonical_graph, graphs)
    assert set(first) == set(second)


@pytest.mark.parametrize("seed", range(6))
def test_memory_and_disk_behave_the_same(seed, tmp_path):
    choices = random.Random(seed)
    path = tmp_path / "database"
    store = Store(path)
    memory, disk = rdflib_turbo.Graph(), rdflib_turbo.Graph(store=store)
    for _ in range(25):
        statement = triple(choices)
        action = choices.randrange(5)
        added = triples(choices)
        for graph in (memory, disk):
            if action < 2:
                graph.add(statement)
            elif action == 2:
                graph.remove(statement)
            elif action == 3:
                graph += added
            else:
                lines = "".join(" ".join(term.n3() for term in row) + " .\n" for row in added)
                graph.parse(data=lines, format="nt")
        assert (statement in disk) == (statement in memory)
        assert spelled(disk) == spelled(memory)
    expected = spelled(memory)
    name = disk.identifier
    store.close()

    # The database keeps the case, and a copy in either direction too.
    store = Store(path)
    disk = rdflib_turbo.Graph(store=store, identifier=name)
    assert spelled(disk) == expected
    copy = rdflib_turbo.Graph()
    copy += disk
    assert spelled(copy) == expected
    other = Store(tmp_path / "copy")
    copied = rdflib_turbo.Graph(store=other)
    copied += memory
    assert spelled(copied) == expected
    for graph in (memory, disk, copy, copied):
        for subject, predicate, value in memory:
            swapped = Literal(str(value), lang=value.language.swapcase())
            assert (subject, predicate, swapped) in graph
            assert subject in set(graph.subjects(predicate, swapped))
    other.close()
    store.close()


@pytest.mark.parametrize(
    "text",
    [
        '{"@context":{"@language":"en-GB"},"@id":"urn:x:s","urn:x:p":"a"}',
        '{"@context":{"p":{"@id":"urn:x:p","@language":"en-GB"}},"@id":"urn:x:s","p":"a"}',
        '{"@id":"urn:x:s","urn:x:p":{"@value":"a","@language":"en-GB"}}',
        '{"@context":{"p":{"@id":"urn:x:p","@container":"@language"}},'
        '"@id":"urn:x:s","p":{"en-GB":"a"}}',
    ],
    ids=["context", "term", "value", "map"],
)
def test_json_ld_keeps_the_case_in_each_place(text):
    for package in (rdflib, rdflib_turbo):
        graph = package.Graph().parse(data=text, format="json-ld")
        assert spelled(graph) == [("urn:x:s", "urn:x:p", "a", "en-GB")]
