"""Names such as ``<#a>`` and ``<c>`` in a document without a base get the one that RDFLib gives."""

import io
import os
from pathlib import Path

import pytest
import rdflib
from rdflib import BNode, Literal, URIRef
from rdflib.exceptions import ParserError
from rdflib.parser import StringInputSource
from rdflib.plugins.sparql import prepareQuery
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
    assert (URIRef("#a"), URIRef("urn:e:b"), URIRef("c")) in rdflib.Graph().parse(
        data=text, format="xml"
    )


def test_rdf_xml_uses_the_base_of_the_graph_if_it_has_no_other(folder):
    """RDFLib keeps "#a" as it is, which the store cannot hold. So the graph's base is used."""
    text = XML.format(start="")
    path = Path("in put.xml")
    path.write_text(text, "utf-8")
    base = "http://g.example/x/"
    expected = rows(rdflib.Graph().parse(data=text, format="xml", publicID=base))
    for source in ("text", "bytes", "bytes as source", "text stream", "byte stream"):
        assert read(lambda: Graph(base=base), SOURCES[source](text, path), format="xml") == expected
    named = Dataset().graph(URIRef("urn:g"), base=base)
    assert rows(named.parse(data=text, format="xml")) == expected
    for options in ({"data": text, "publicID": "http://p.example/"}, {"source": path}):
        found = rows(Graph(base=base).parse(**options, format="xml"))
        assert found == rows(rdflib.Graph().parse(**options, format="xml"))
    text = XML.format(start='xml:base="http://t.example/"')
    assert ("http://t.example/#a", "urn:e:b", "http://t.example/c") in rows(
        Graph(base=base).parse(data=text, format="xml")
    )


def test_rdf_xml_does_not_use_a_relative_base_of_the_graph(folder):
    for start in ('xml:base="http://t.example/"', ""):
        text = XML.format(start=start)
        if not start:
            text = text.replace('"#a"', '"urn:a"').replace('"c"', '"urn:c"')
            text = text.replace("../é", "urn:e").replace("d?q=1", "urn:d")
        expected = rows(rdflib.Graph(base="rel/").parse(data=text, format="xml"))
        assert rows(Graph(base="rel/").parse(data=text, format="xml")) == expected
    with pytest.raises(ValueError, match="relative IRI <#a> without a base"):
        Graph(base="rel/").parse(data=XML.format(start=""), format="xml")


@pytest.mark.parametrize(("original", "kind"), FAMILIES)
def test_rdf_xml_does_not_use_a_relative_public_id(original, kind):
    """RDFLib puts it before the names, so they stay relative, and the store has no such names."""
    absolute = XML.replace('"#a"', '"urn:a"').replace('"c"', '"urn:c"')
    absolute = absolute.replace("../é", "urn:e").replace("d?q=1", "urn:d")
    for text in (XML.format(start='xml:base="http://t.example/"'), absolute.format(start="")):
        options = {"data": text, "format": "xml", "publicID": "rel/x"}
        expected = rows(original().parse(**options))
        assert rows(kind().parse(**options)) == expected != []
    # Another base than the one that the caller gave would be a silent mistake.
    for base in (None, "http://b.example/"):
        with pytest.raises(ValueError, match="relative IRI <#a> without a base"):
            Graph(base=base).parse(data=XML.format(start=""), format="xml", publicID="rel/x")


@pytest.mark.parametrize("public_id", ["x:y/z", "C:/w/f.rdf"])
@pytest.mark.parametrize("syntax", ["xml", "turtle"])
def test_a_public_id_is_no_windows_path(syntax, public_id):
    xml = XML.format(start="").replace('"c"', '"urn:c"').replace("../é", "urn:e")
    text = {"xml": xml.replace("d?q=1", "urn:d"), "turtle": "<#a> <urn:e:b> <urn:c> ."}[syntax]
    for source in (text, text.encode()):
        read = Graph().parse(data=source, format=syntax, publicID=public_id)
        assert URIRef(f"{public_id}#a") in set(read.subjects())


@pytest.mark.parametrize("syntax", ["turtle", "n3", "trig"])
def test_a_name_that_is_only_a_query_keeps_the_file_name_of_the_base(syntax):
    """As RFC 3986 says in 5.2.2. RDFLib drops the last part of the path."""
    text = "@base <http://h.example/d/e> . <?q=1> <urn:p> <x> ."
    found = []
    for kind in (rdflib.Dataset, Dataset):
        [subject] = {s for s, _, _, _ in kind().parse(data=text, format=syntax).quads()}
        found.append(str(subject))
    assert found == ["http://h.example/d/?q=1", "http://h.example/d/e?q=1"]


ABSOLUTE = {
    "turtle": '@prefix e: <urn:e:> . <http://a/> e:p <urn:x>, "a", e:c .',
    "trig": '<urn:g> { <http://a/> <urn:p> "a" }',
    "json-ld": """[{"@id": "http://a/", "@type": ["urn:T"], "urn:p": [
        {"@value": "not \\"a\\" name", "@language": "en"}, {"@id": "_:b"}]}]""",
}


@pytest.mark.parametrize("syntax", ABSOLUTE)
def test_a_short_document_without_relative_names_asks_for_no_folder(syntax, folder, monkeypatch):
    expected = rows(rdflib.Dataset().parse(data=ABSOLUTE[syntax], format=syntax))
    monkeypatch.setattr(Path, "cwd", lambda: pytest.fail("asked for the folder"))
    assert rows(Dataset().parse(data=ABSOLUTE[syntax], format=syntax)) == expected


@pytest.mark.parametrize("size", (0, 10_000))
@pytest.mark.parametrize("syntax", (*ABSOLUTE, "n3", "xml"))
def test_a_document_can_be_read_when_the_folder_is_gone(syntax, size, folder):
    text = ABSOLUTE.get(syntax, ABSOLUTE["turtle"])
    if syntax == "xml":
        text = XML.format(start='xml:base="http://t.example/"')
    text += " " * size
    expected = rows(rdflib.Dataset().parse(data=text, format=syntax))
    try:
        folder.rmdir()
    except OSError:
        pytest.skip("this system keeps a folder that is in use")
    assert rows(Dataset().parse(data=text, format=syntax)) == expected
    given = {"data": DOCUMENTS["turtle"], "format": "turtle"}
    public_id = "file:///a/b"
    assert ("file:///a/b#a", "urn:e:b", "file:///a/c") in rows(
        Graph().parse(**given, publicID=public_id)
    )
    for public_id in (None, "rel/x"):
        with pytest.raises(ValueError, match="without a base"):
            Graph().parse(**given, publicID=public_id)
        # The parser would drop these statements. The second document could have such a name.
        for data in (DOCUMENTS["json-ld"], '{"@id": "urn:s", "urn:p": "a word"}' + " " * size):
            graph = Graph()
            with pytest.raises(FileNotFoundError):
                graph.parse(data=data, format="json-ld", publicID=public_id)
            assert len(graph) == 0


@pytest.mark.parametrize("name", (None, "rel/x"))
def test_a_folder_that_cannot_be_read_is_an_error_only_if_it_is_needed(name, folder, monkeypatch):
    """As the test above, also on Windows, which does not remove a folder that is in use."""

    def gone():
        raise FileNotFoundError("the folder is gone")

    long = " " * 10_000
    read_well = [(ABSOLUTE[syntax] + long, syntax) for syntax in ("turtle", "json-ld")]
    expected = [
        rows(rdflib.Dataset().parse(data=text, format=syntax)) for text, syntax in read_well
    ]
    monkeypatch.setattr(Path, "cwd", gone)
    monkeypatch.setattr(os, "getcwd", gone)
    found = [
        rows(Dataset().parse(data=text, format=syntax, publicID=name)) for text, syntax in read_well
    ]
    assert found == expected
    for text in (DOCUMENTS["json-ld"], DOCUMENTS["json-ld"] + long):
        with pytest.raises(FileNotFoundError, match="the folder is gone"):
            Graph().parse(data=text, format="json-ld", publicID=name)
    with pytest.raises(ValueError, match="without a base"):
        Graph().parse(data=DOCUMENTS["turtle"], format="turtle", publicID=name)


HIDDEN = {
    "turtle": (
        r"<\u0063> <urn:p> <urn:o> .",
        "@prefix : <> . :a <urn:p> <urn:o> .",
        "@prefix e: <e/> . e:a <urn:p> <urn:o> .",
        "@base <b/> . <urn:s> <urn:p> <c> .",
        "<urn:s> <urn:p> <a/b:c>, <?x:y>, <#x:y> .",
        '<urn:s> <urn:p> "x"^^<t> .',
    ),
    "n3": (":a :b :c .", "<a> <urn:p> 1 ."),
    "json-ld": (
        r'{"@id": "\u0063", "urn:p": {"@id": "urn:o"}}',
        '{"@id": "a/b:c", "urn:p": {"@id": "#x:y"}}',
        '{"@context": {"@base": "b/"}, "@id": "urn:s", "urn:p": {"@id": "?x:y"}}',
        '{"@context": {"@vocab": "urn:v:", "id": "@id"}, "id": "c", "p": 1}',
        '{"@context": {"p": {"@id": "urn:p", "@type": "@id"}}, "@id": "urn:s", "p": "c"}',
        '{"@id": "urn:s", "urn:p": {"@value": "v", "@type": "t"}}',
        '{"@id": "urn:s", "@type": "T"}',
        '{"@id": "", "urn:p": {"@value": "\\\\"}}',
    ),
}


@pytest.mark.parametrize("size", (0, 10_000))
@pytest.mark.parametrize(
    ("syntax", "text"), [(syntax, text) for syntax, texts in HIDDEN.items() for text in texts]
)
def test_a_relative_name_is_never_overlooked(syntax, text, size, folder):
    text += " " * size
    # With the folder as public ID, the text is not searched.
    place = f"{Path.cwd().as_uri()}/"
    expected, found = (
        sorted(
            [term.n3() for term in row]
            for row in Graph().parse(data=text, format=syntax, publicID=public_id)
        )
        for public_id in (place, None)
    )
    assert found == expected
    assert any("<file:" in term for row in found for term in row)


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


@pytest.mark.parametrize("start", ("", "BASE <b/>", "BASE <http://e/a/>"))
@pytest.mark.parametrize(
    "body",
    (
        "SELECT ?o { <x> <p> ?o }",
        'SELECT ?o (IRI("z") AS ?i) { <x> <p> ?o }',
        "CONSTRUCT { <urn:s> <urn:p> ?o } { <x> <p> ?o }",
        "SELECT ?o FROM <g> { <x> <p> ?o }",
        "SELECT ?g ?o FROM NAMED <g> { GRAPH ?g { <x> <p> ?o } }",
    ),
)
def test_a_prepared_query_takes_the_same_base(start, body):
    data = Dataset()
    data.update(f"{start} INSERT DATA {{ <x> <p> 1 GRAPH <g> {{ <x> <p> 2 }} }}")
    text = f"{start} {body}"
    answers = [
        [tuple(map(str, row)) for row in data.query(query)] for query in (text, prepareQuery(text))
    ]
    assert answers[0] and answers[0] == answers[1]
    if "FROM" not in body:  # RDFLib would open a file.
        reference = rdflib.Graph()
        reference.update(f"{start} INSERT DATA {{ <x> <p> 1 }}")
        for query in (text, prepareQuery(text)):
            assert [tuple(map(str, row)) for row in reference.query(query)] == answers[0]


def test_a_prepared_query_after_two_bases():
    """RDFLib forgets the first base. The text of a query resolves the second one against it."""
    graph = Graph()
    graph.update("INSERT DATA { <b/x> <b/p> 1 }")
    query = "BASE <http://e/a/> BASE <b/> SELECT ?o { <x> <p> ?o }"
    assert len(graph.query(prepareQuery(query))) == 1 and len(graph.query(query)) == 0
