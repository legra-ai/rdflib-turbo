"""Names such as ``<#a>`` and ``<c>`` in a document without a base get the one that RDFLib gives."""

import io
import os
from pathlib import Path

import pytest
import rdflib
from rdflib import BNode, Literal, URIRef
from rdflib.exceptions import ParserError
from rdflib.parser import StringInputSource
from rdflib_turbo import Dataset, Graph, Store

XML = (
    '<rdf:RDF {start} xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">'
    '<rdf:Description rdf:about="#a"><e:b rdf:resource="c"/><e:b rdf:resource="../é"/>'
    '<e:b rdf:resource="d?q=1"/></rdf:Description></rdf:RDF>'
)
TRIPLES = "<#a> <urn:e:b> <c>, <../é>, <d?q=1>, <>, _:z ."
JSON = (
    '{{{start}"@id":"#a","urn:e:b":[{{"@id":"c"}},{{"@id":"../é"}},{{"@id":"d?q=1"}},'
    '{{"@id":""}},{{"@id":"_:z"}}]}}'
)
DOCUMENTS = {
    "turtle": TRIPLES,
    "n3": f"<g> <urn:e:b> <#a> . {TRIPLES}",
    "trig": f"<g> {{ {TRIPLES} }} {TRIPLES}",
    "json-ld": JSON.format(start=""),
}
SOURCES = {
    "text": lambda text, path: {"data": text},
    "bytes": lambda text, path: {"data": text.encode()},
    "bytes as source": lambda text, path: {"source": text.encode()},
    "text stream": lambda text, path: {"source": io.StringIO(text)},
    "byte stream": lambda text, path: {"source": io.BytesIO(text.encode())},
    "file": lambda text, path: {"file": path.open("rb")},
    "path": lambda text, path: {"source": path},
    "name": lambda text, path: {"source": str(path)},
    "location": lambda text, path: {"location": str(path)},
    "absolute location": lambda text, path: {"location": str(path.absolute())},
    "location as IRI": lambda text, path: {"location": path.absolute().as_uri()},
}
PUBLIC_IDS = (None, "", "http://p.example/x/y", "http://p.example/x/y#z", "rel/x", "../up")
STARTS = {
    "no base": "",
    "absolute base": "@base <http://t.example/u/v> . ",
    "relative base": "@base <sub/> . ",
}
FAMILIES = ((rdflib.Graph, Graph), (rdflib.Dataset, Dataset))


@pytest.fixture
def folder(tmp_path, monkeypatch):
    place = tmp_path / "a folder é"
    place.mkdir()
    monkeypatch.chdir(place)
    return place


def rows(graph):
    statements = graph.quads() if isinstance(graph, rdflib.Dataset) else graph
    terms = (tuple(getattr(term, "identifier", term) for term in row) for row in statements)
    return sorted(
        tuple("_:" if isinstance(term, BNode) else str(term) for term in row) for row in terms
    )


def read(kind, given, **options):
    try:
        return rows(kind().parse(**given, **options))
    finally:
        if "file" in given:
            given["file"].close()


@pytest.mark.parametrize("kinds", FAMILIES, ids=("Graph", "Dataset"))
@pytest.mark.parametrize("public_id", PUBLIC_IDS)
@pytest.mark.parametrize("source", SOURCES)
@pytest.mark.parametrize("syntax", DOCUMENTS)
def test_the_base_of_every_source_is_the_one_of_rdflib(kinds, public_id, source, syntax, folder):
    text = DOCUMENTS[syntax]
    path = Path(f"in put é.{syntax}")
    path.write_text(text, "utf-8")
    expected, found = (
        read(kind, SOURCES[source](text, path), format=syntax, publicID=public_id) for kind in kinds
    )
    assert found == expected
    assert len(found) >= 5


@pytest.mark.parametrize("kinds", FAMILIES, ids=("Graph", "Dataset"))
@pytest.mark.parametrize("start", STARTS)
@pytest.mark.parametrize("syntax", ("turtle", "n3", "trig"))
def test_a_base_in_the_text_comes_first(kinds, start, syntax, folder):
    expected, found = (
        rows(kind().parse(data=STARTS[start] + DOCUMENTS[syntax], format=syntax)) for kind in kinds
    )
    assert found == expected


@pytest.mark.parametrize("base", ('"http://t.example/u/v"', '"sub/"', "null"))
def test_a_base_in_json_ld_comes_first(base, folder):
    text = JSON.format(start=f'"@context":{{"@base":{base}}},')
    expected, found = (
        rows(kind().parse(data=text, format="json-ld")) for kind in (rdflib.Graph, Graph)
    )
    assert found == expected


@pytest.mark.parametrize("syntax", (*DOCUMENTS, "xml"))
@pytest.mark.parametrize("own", (False, True))
def test_an_open_file_has_the_same_base_as_its_path(syntax, own, folder):
    """RDFLib takes the name for an IRI: a space stays one, and JSON-LD is then lost."""
    text = DOCUMENTS.get(syntax) or XML.format(start='xml:base="http://t.example/u"')
    path = Path(f"in put#1.{syntax}")
    path.write_text(text, "utf-8")
    with path.open("rb") if own else path.open(encoding="utf-8") as opened:
        found = rows(Graph().parse(opened, format=syntax))
    assert found == rows(rdflib.Graph().parse(path, format=syntax))


def test_a_pipe_has_no_name(folder):
    reading, writing = os.pipe()
    os.write(writing, TRIPLES.encode())
    os.close(writing)
    with os.fdopen(reading, "rb") as pipe:
        found = rows(Graph().parse(pipe, format="turtle"))
    assert found == rows(rdflib.Graph().parse(data=TRIPLES, format="turtle"))


@pytest.mark.parametrize("name", ("rel/x", "http://p.example/x/y"))
def test_an_input_source_has_a_place(name, folder):
    def given():
        return StringInputSource(TRIPLES.encode(), system_id=name)

    found = rows(Graph().parse(given(), format="turtle"))
    assert found == rows(rdflib.Graph().parse(given(), format="turtle"))


@pytest.mark.parametrize("syntax", DOCUMENTS)
def test_the_base_of_a_graph_is_for_writing(syntax, folder):
    expected, found = (
        rows(kind(base="http://g.example/x").parse(data=DOCUMENTS[syntax], format=syntax))
        for kind in (rdflib.Graph, Graph)
    )
    assert found == expected
    union = Dataset(default_graph_base="http://g.example/x")
    expected = rdflib.Dataset(default_graph_base="http://g.example/x")
    for graph in (union, expected):
        graph.parse(data=DOCUMENTS[syntax], format=syntax)
    assert rows(union) == rows(expected)


def test_a_formula_has_the_same_base(folder):
    text = "<#a> <says> { <c> <urn:p> ?x } ."
    names = []
    for kind in (rdflib.Graph, Graph):
        graph = kind().parse(data=text, format="n3")
        ((subject, says, formula),) = graph
        names.append((subject, says, *formula.subjects()))
    assert names[0] == names[1]


@pytest.mark.parametrize("syntax", ("turtle", "n3", "trig"))
def test_a_store_needs_a_base(syntax, folder):
    with pytest.raises(ValueError, match="without a base"):
        Store().parse(data="<#a> <urn:b> <c> .", format=syntax)
    with pytest.raises(ValueError):
        Store().update("INSERT DATA { <a> <b> <c> }")
    with pytest.raises(ValueError):
        Store().query("ASK { <a> <b> <c> }")


def test_a_store_drops_relative_names_of_json_ld_unless_it_has_a_base(folder):
    """The standard says so. The README names publicID as the way."""
    store = Store()
    store.parse(data=DOCUMENTS["json-ld"], format="json-ld")
    assert len(store) == 0
    store.parse(data=DOCUMENTS["json-ld"], format="json-ld", publicID="http://e.example/")
    assert len(store) == 5


def test_rdf_xml_without_a_base_is_an_error(folder):
    """RDFLib keeps the names as they are written: they mean nothing outside the document."""
    text = XML.format(start="")
    path = Path("in put.xml")
    path.write_text(text, "utf-8")
    for source in ("text", "bytes", "bytes as source", "text stream", "byte stream"):
        for public_id in (None, ""):
            graph = Graph()
            with pytest.raises(ValueError, match="relative IRI <#a> without a base"):
                graph.parse(**SOURCES[source](text, path), format="xml", publicID=public_id)
            assert len(graph) == 0
    with path.open("rb") as opened, pytest.raises(ValueError, match="without a base"):
        Graph().parse(opened, format="xml")
    with pytest.raises(ValueError, match="without a base"):
        Store().parse(data=text, format="xml")
    with pytest.raises(ValueError, match="Invalid base IRI"):
        Graph().parse(data=text, format="xml", publicID="rel/x")
    assert (URIRef("#a"), URIRef("urn:e:b"), URIRef("c")) in rdflib.Graph().parse(
        data=text, format="xml"
    )


@pytest.mark.parametrize("source", ("file", "path", "name", "location"))
def test_a_file_of_rdf_xml_is_its_own_base(source, folder):
    text = XML.format(start="")
    path = Path("in put.xml")
    path.write_text(text, "utf-8")
    expected, found = (
        read(kind, SOURCES[source](text, path), format="xml") for kind in (rdflib.Graph, Graph)
    )
    assert found == expected


@pytest.mark.parametrize("syntax", ("nt", "nquads"))
def test_line_formats_have_no_relative_names(syntax, folder):
    for kind in (rdflib.Dataset, Dataset):
        with pytest.raises((ValueError, ParserError)):
            kind().parse(data="<#a> <urn:b> <urn:c> .", format=syntax)


UPDATES = (
    "INSERT DATA { <a> <b> <c> }",
    "INSERT DATA { <> <b> <#c> }",
    "INSERT DATA { <../a> <./b> <//h/c> . <?q> <x/y> 'v'^^<type> }",
    "INSERT DATA { GRAPH <g> { <a> <b> <c> } }",
    "PREFIX p: <x#> INSERT DATA { p:a p:b p: }",
    "PREFIX p: <> INSERT DATA { p:a p:b <c> }",
    "BASE <rel/> INSERT DATA { <a> <b> <../c> }",
    "BASE <http://e.example/x/> INSERT DATA { <a> <../b> <#c> }",
    "INSERT DATA { <a> <b> <c> } ; DELETE { ?s <b> <c> } INSERT { ?s <d> <e> } WHERE { ?s <b> <c> }",
    "INSERT DATA { <a> <b> <c>, <d> } ; DELETE DATA { <a> <b> <c> }",
)
QUERIES = (
    "SELECT ?s { ?s <b> <c> }",
    "SELECT ?s { ?s <x/b> <> }",
    "SELECT ?s { ?s ?p ?o FILTER(?s = <a>) }",
    "SELECT ?s ?p { VALUES ?s { <a> <#f> } ?s ?p ?o }",
    "SELECT ?o { <a> <b>+ ?o }",
    'SELECT (IRI("a") AS ?x) (STR(<a>) AS ?y) (<a> AS ?z) ("v"^^<type> AS ?t) {}',
    "SELECT ?s { ?s ?p ?o FILTER NOT EXISTS { ?s <b> <c> } }",
    "PREFIX p: <x/> SELECT ?s { ?s p:b ?o }",
)


@pytest.mark.parametrize("update", UPDATES)
def test_an_update_without_a_base_keeps_the_names(update):
    # RDFLib raises for an update of a Dataset without GRAPH.
    kinds = (rdflib.Dataset, Dataset) if "GRAPH" in update else (rdflib.Graph, Graph)
    expected, found = (kind() for kind in kinds)
    for graph in (expected, found):
        graph.update(update)
    assert rows(found) == rows(expected)
    assert rows(found)


@pytest.mark.parametrize(
    "update",
    (
        "CLEAR GRAPH <g>",
        "DROP GRAPH <g>",
        "COPY <g> TO <h>",
        "MOVE <g> TO <h>",
        "ADD <g> TO <h>",
        "WITH <g> DELETE { ?s ?p ?o } INSERT { ?s <n> ?o } WHERE { ?s ?p ?o }",
        "INSERT { <r> <r> ?x } WHERE { GRAPH <g> { ?s ?p ?o } BIND(<f>(?o) AS ?x) }",
    ),
)
def test_a_graph_can_have_a_relative_name(update):
    expected, found = rdflib.Dataset(), Dataset()
    for graph in (expected, found):
        graph.graph(URIRef("g")).add((URIRef("a"), URIRef("b"), URIRef("c")))
        graph.update(update)
    assert rows(found) == rows(expected)


def test_from_and_using_name_a_graph_and_open_nothing():
    """RDFLib opens the name as a file or an address, and raises if there is none."""
    dataset = Dataset()
    dataset.graph(URIRef("g")).add((URIRef("a"), URIRef("b"), URIRef("c")))
    assert list(dataset.query("SELECT ?s FROM <g> { ?s <b> ?o }")) == [(URIRef("a"),)]
    dataset.update("INSERT { GRAPH <n> { ?s ?p ?o } } USING <g> WHERE { ?s ?p ?o }")
    assert ("a", "b", "c", "n") in rows(dataset)


@pytest.mark.parametrize("query", QUERIES)
def test_a_query_without_a_base_keeps_the_names(query):
    answers = []
    for kind in (rdflib.Graph, Graph):
        graph = kind()
        graph.add((URIRef("a"), URIRef("b"), URIRef("c")))
        graph.add((URIRef("#f"), URIRef("x/b"), URIRef("")))
        answers.append(sorted(graph.query(query)))
    assert answers[0] == answers[1]
    assert answers[1]


def test_a_base_in_the_query_leaves_bound_names_alone():
    graph = Graph()
    graph.add((URIRef("a"), URIRef("b"), URIRef("c")))
    assert graph.query("ASK { <a> <b> ?x }").askAnswer
    query = "BASE <http://e.example/> SELECT ?o { ?s ?p ?o }"
    assert list(graph.query(query, initBindings={"s": URIRef("a")})) == [(URIRef("c"),)]


@pytest.mark.parametrize("name", ("a b", "%zz", "a{b}", 'a"b'))
def test_a_name_that_is_no_iri_is_still_refused(name):
    graph = Graph()
    with pytest.raises(ValueError):
        graph.update(f"INSERT DATA {{ <{name}> <urn:b> {Literal(1).n3()} }}")
    assert len(graph) == 0
