"""A list is written once, whatever the names of its blank nodes are."""

import json
import random

import pytest
import rdflib
from rdflib import RDF, BNode, Literal, URIRef
from rdflib_turbo import Dataset, Graph
from rdflib_turbo._serialization import permitted_format
from rdflib_turbo.compare import isomorphic

from .reference_warnings import DEFAULT_CONTEXT

pytestmark = DEFAULT_CONTEXT

FORMATS = ("turtle", "longturtle", "n3", "trig")
PREFIX = "@prefix : <http://e/> . @prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> . "
DOCUMENTS = {
    "in a shared node": ":s :p _:o . :t :p _:o . _:o :q [ :r ( :a :b :c ) ] .",
    "in a cycle": "_:x :p _:y . _:y :p _:x . _:x :q ( :a :b ) .",
    "in a list": ":s :p _:o . :t :p _:o . _:o :r ( :a ( :b :c ) () ( ( :d ) ) ) .",
    "shared": ":s :p _:l . :t :p _:l . _:l rdf:first :a ; rdf:rest ( :b :c ) .",
    "with a shared tail": ":s :p ( :a :b ) . :t :p [ rdf:first :c ; rdf:rest _:l ] . "
    ":u :p _:l . _:l rdf:first :d ; rdf:rest () .",
    "as subject": "( :a :b ) :p ( :c [ :q ( :d :e ) ] ) .",
    "with another property": ":s :p [ rdf:first :a ; rdf:rest ( :b ) ; :q :c ] .",
    "with two values": ":s :p [ rdf:first :a , :b ] , [ rdf:first :a , :b ; rdf:rest () ] .",
    "without an end": ":s :p [ rdf:first :a ; :q :b ] , [ rdf:first :a ] .",
    "with an IRI as cell": ":s :p [ rdf:first :a ; rdf:rest :l ] . :l rdf:first :b ; rdf:rest () .",
    "without a start": "_:l rdf:first :a ; rdf:rest _:l . :s :p _:l .",
    "in a circle": "_:l rdf:first :a ; rdf:rest _:m . _:m rdf:first :b ; rdf:rest _:l .",
}


def renamed(graph, seed):
    """The graph with other names, which RDFLib writes in the order of their text."""
    names, choice = {}, random.Random(seed)

    def name(term):
        if not isinstance(term, BNode):
            return term
        return names.setdefault(term, BNode(f"b{choice.getrandbits(64):016x}"))

    result = Graph()
    for triple in sorted(graph):
        result.add(tuple(map(name, triple)))
    return result


def written_and_read(graph, syntax):
    if syntax != "trig":
        text = graph.serialize(format=syntax)
        return Graph().parse(data=text, format=syntax.removeprefix("long"))
    dataset = Dataset()
    for triple in graph:
        dataset.add(triple)
    read = Dataset().parse(data=dataset.serialize(format="trig"), format="trig")
    result = Graph()
    for triple in read.triples((None, None, None)):
        result.add(triple)
    return result


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("document", DOCUMENTS)
def test_a_list_survives(document, syntax):
    graph = Graph().parse(data=PREFIX + DOCUMENTS[document], format="turtle")
    for seed in range(40):
        original = renamed(graph, seed)
        assert isomorphic(original, written_and_read(original, syntax))


def generated(seed):
    """Lists with cells that are shared, incomplete, nested or in a circle."""
    choice = random.Random(seed)
    nodes = [BNode(f"b{choice.getrandbits(64):016x}") for _ in range(7)]
    names = [URIRef("http://e/s"), URIRef("http://e/t")]
    predicates = [RDF.first, RDF.rest, URIRef("http://e/p"), URIRef("http://e/q")]
    triples = []
    for node, following in zip(nodes[:4], [*nodes[1:4], RDF.nil], strict=True):
        triples.append((node, RDF.first, choice.choice([Literal("x"), *nodes[4:]])))
        triples.append((node, RDF.rest, following))
    triples.append((choice.choice(names + nodes), predicates[2], choice.choice(nodes)))
    for _ in range(choice.randrange(5)):
        subject = choice.choice(names + nodes)
        predicate = choice.choice(predicates[choice.randrange(3) :])
        triples.append((subject, predicate, choice.choice([RDF.nil, *names, *nodes])))
    return triples


@pytest.mark.parametrize("syntax", FORMATS[:3])
def test_generated_lists_survive_and_correct_output_stays_rdflibs(syntax):
    same = repaired = 0
    for seed in range(400):
        ours, reference = Graph(), rdflib.Graph()
        for triple in generated(seed):
            ours.add(triple)
            reference.add(triple)
        text = ours.serialize(format=syntax)
        read = Graph().parse(data=text, format=syntax.removeprefix("long"))
        assert isomorphic(ours, read), text
        if has_circular_list(ours):
            # RDFLib does not finish.
            continue
        written = reference.serialize(format=syntax)
        if written == text:
            same += 1
            continue
        read = Graph().parse(data=written, format=syntax.removeprefix("long"))
        assert not isomorphic(ours, read), written
        repaired += 1
    assert same > 100
    assert repaired > 20


def has_circular_list(graph):
    following = {cell: set(graph.objects(cell, RDF.rest)) for cell in graph.subjects(RDF.rest)}
    for start in following:
        reached = set(following[start])
        while start not in reached:
            further = {end for cell in reached for end in following.get(cell, ())} - reached
            if not further:
                break
            reached |= further
        else:
            return True
    return False


@pytest.mark.parametrize("syntax", ("trig", "turtle"))
def test_lists_in_named_graphs_survive(syntax):
    for seed in range(100):
        dataset = Dataset()
        for part in range(3):
            graph = dataset.graph(URIRef(f"http://e/g{part}"))
            for triple in generated(seed + part):
                graph.add(triple)
        if syntax == "trig":
            read = Dataset().parse(data=dataset.serialize(format="trig"), format="trig")
            assert isomorphic(dataset, read)
        else:
            for part in range(3):
                graph = dataset.graph(URIRef(f"http://e/g{part}"))
                copy = Graph().parse(data=graph.serialize(format=syntax), format=syntax)
                assert isomorphic(Graph().parse(data=graph.serialize(format="nt")), copy)


STRUCTURES = {
    "a shared node four levels down": ":s :a [ :b [ :c [ :d _:x ] , [ :e _:x ] ] ] . _:x :p 1 .",
    "nodes that only mention each other": "_:x :p _:y . _:y :p _:x ; :q :a .",
    "a node that mentions itself": "_:x :p _:x ; :q ( :a ) .",
    "a list of lists": ":s :p ( ( :a ( :b ) ) () ( () ) ) .",
    "empty lists": ":s :p () ; :q ( ) . () :p :a .",
    "a list of literals": ':s :p ( 1 "a"@en "" false 0 "x"^^:t ) .',
    "a shared item": ":s :p ( _:x :a _:x ) . _:x :q :b .",
    "a list with its type": ":s :p [ a rdf:List ; rdf:first :a ; rdf:rest () ] .",
    "an item twice": ":s :p ( :a :a ) . :a :q ( :a ) .",
}
CONTEXTS = {
    "none": None,
    "prefix": {"e": "http://e/"},
    "vocabulary": {"@vocab": "http://e/"},
    "list term": {"p": {"@id": "http://e/p", "@container": "@list"}},
    "list term of names": {"p": {"@id": "http://e/p", "@container": "@list", "@type": "@id"}},
    "list term of integers": {
        "p": {
            "@id": "http://e/p",
            "@container": "@list",
            "@type": "http://www.w3.org/2001/XMLSchema#integer",
        }
    },
    "name term": {"p": {"@id": "http://e/p", "@type": "@id"}},
    "set term": {"p": {"@id": "http://e/p", "@container": "@set"}},
}


def examples():
    for text in [*DOCUMENTS.values(), *STRUCTURES.values()]:
        document = Graph().parse(data=PREFIX + text, format="turtle")
        for seed in range(6):
            yield renamed(document, seed)
    for seed in range(100):
        graph = Graph()
        for triple in generated(seed):
            graph.add(triple)
        yield graph


@pytest.mark.parametrize("use_rdf_type", (False, True))
@pytest.mark.parametrize("use_native_types", (False, True))
@pytest.mark.parametrize("context", CONTEXTS)
def test_json_ld_has_every_statement_once(context, use_native_types, use_rdf_type):
    for graph in examples():
        text = graph.serialize(
            format="json-ld",
            context=CONTEXTS[context],
            use_native_types=use_native_types,
            use_rdf_type=use_rdf_type,
        )
        assert isomorphic(graph, Graph().parse(data=text, format="json-ld")), text


@pytest.mark.parametrize("context", CONTEXTS)
def test_json_ld_of_named_graphs_has_every_statement_once(context):
    for seed in range(60):
        dataset = Dataset()
        for part in range(3):
            graph = dataset.graph(URIRef(f"http://e/g{part}")) if part else dataset
            # Two of the graphs mention the same blank nodes.
            for triple in generated(seed + part // 2):
                graph.add(triple)
        text = dataset.serialize(format="json-ld", context=CONTEXTS[context])
        assert isomorphic(dataset, Dataset().parse(data=text, format="json-ld")), text


@pytest.mark.parametrize("named", ("none", "empty", "filled"))
@pytest.mark.parametrize("count", (0, 1, 3))
@pytest.mark.parametrize("context", (None, {"e": "http://e/"}))
def test_json_ld_keeps_the_default_graph(context, count, named):
    ours, reference = Dataset(), rdflib.Dataset()
    for dataset in (ours, reference):
        for index in range(count):
            dataset.add((URIRef(f"http://e/s{index}"), URIRef("http://e/p"), Literal("x")))
        if named != "none":
            graph = dataset.graph(URIRef("http://e/g"))
            if named == "filled":
                graph.add((URIRef("http://e/s0"), URIRef("http://e/q"), Literal("y")))
    text = ours.serialize(format="json-ld", context=context)
    assert isomorphic(ours, Dataset().parse(data=text, format="json-ld"))

    def canonical(document):
        if isinstance(document, list):
            return sorted((canonical(value) for value in document), key=repr)
        if isinstance(document, dict):
            return {name: canonical(value) for name, value in sorted(document.items())}
        return document

    written = json.loads(reference.serialize(format="json-ld", context=context))
    same = canonical(json.loads(text)) == canonical(written)
    # Only a list can turn the default graph into a graph without a name.
    assert same == (count < 2 or named == "none" or (context is not None and named == "empty"))


@pytest.mark.parametrize("depth", (1, 2, 3, 5, 50))
def test_pretty_xml_has_every_statement_once(depth):
    for graph in examples():
        text = graph.serialize(format="pretty-xml", max_depth=depth)
        assert isomorphic(graph, Graph().parse(data=text, format="xml")), text


@pytest.mark.parametrize("syntax", ("json-ld", "pretty-xml"))
def test_correct_output_stays_rdflibs(syntax):
    """The order of the nodes comes from the graph, so both write the same RDFLib graph."""
    parser = syntax.removeprefix("pretty-")
    same = 0
    plain = "@prefix : <http://e/> . :s :p ( :a :b ) , [ :q :a ; a :T ] ; :r _:x . :t :r _:x ."
    ordinary = [rdflib.Graph().parse(data=plain, format="turtle") for _ in range(5)]
    for graph in [*examples(), *ordinary]:
        reference = rdflib.Graph()
        for triple in graph:
            reference.add(triple)
        try:
            written = reference.serialize(format=syntax)
            read = Graph().parse(data=written, format=parser)
        except ValueError:
            continue
        if isomorphic(graph, read):
            name = permitted_format(reference, None, syntax)
            assert reference.serialize(format=name) == written
            same += 1
    assert same >= 5


@pytest.mark.parametrize("syntax", ["turtle", "n3", "nt", "xml", "json-ld", "unknown"])
def test_released_versions_of_pyshacl_turbo_get_only_a_name(syntax):
    # They give the answer to RDFLib's own Graph.serialize as the format.
    reference = rdflib.Graph().parse(data="<http://e/s> <http://e/p> ( 1 2 ) .", format="turtle")
    for destination in (None, "report"):
        name = permitted_format(reference, destination, syntax)
        assert isinstance(name, str)
        if syntax != "unknown":
            text = reference.serialize(format=name)
            assert isomorphic(rdflib.Graph().parse(data=text, format=syntax), reference)
