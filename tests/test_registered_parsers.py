"""Formats without a native reader are read by the parser registered with RDFLib."""

import json
from io import BytesIO, StringIO
from xml.sax import SAXParseException

import pytest
from rdflib import BNode, Literal, URIRef, plugin
from rdflib.graph import Dataset as ReferenceDataset
from rdflib.graph import Graph as ReferenceGraph
from rdflib.parser import InputSource, Parser, PythonInputSource, StringInputSource
from rdflib_turbo import Dataset, Graph
from rdflib_turbo._parsers import _RowBatch

EX = "http://example.org/"
S, P, G = URIRef(EX + "s"), URIRef(EX + "p"), URIRef(EX + "g")
OLD = (URIRef(EX + "old"), P, Literal("o"))
DEFAULT = URIRef("urn:x-rdflib:default")

TRIX = f"""<?xml version="1.0" encoding="%s"?>
<TriX xmlns="http://www.w3.org/2004/03/trix/trix-1/"><graph><uri>{G}</uri>
<triple><uri>{S}</uri><uri>{P}</uri><plainLiteral xml:lang="fr">é</plainLiteral></triple>
</graph></TriX>"""
HEXT = "\n".join(
    json.dumps(row, ensure_ascii=False)
    for row in (
        [S, P, "é", "http://www.w3.org/2001/XMLSchema#string", "", ""],
        [S, P, "_:b", "localId", "", G],
    )
)
PATCH = f"""TX .
PA ex <{EX}> .
A <{S}> <{P}> "é" .
A <{S}> <{P}> "named" <{G}> .
D <{OLD[0]}> <{P}> "o" .
D <{OLD[0]}> <{P}> "o" <{G}> .
TC .
"""
DOCUMENTS = {"trix": TRIX % "UTF-8", "hext": HEXT, "patch": PATCH}


class Recorder(Parser):
    """A parser that a user registers."""

    def parse(self, source, sink, **options):
        text = (source.getCharacterStream() or source.getByteStream()).read()
        sink.add((S, P, Literal(json.dumps([str(text), options], sort_keys=True))))


class HalfWay(Parser):
    def parse(self, source, sink, **options):
        sink.add((S, P, Literal("half")))
        sink.bind("half", URIRef(EX))
        assert (S, P, Literal("half")) in sink
        raise LookupError("half way")


class Envelope(Parser):
    """A parser that hands what it finds to another registered parser."""

    def parse(self, source, sink, **options):
        sink.add((S, P, Literal("envelope")))
        sink.parse(data=source.getByteStream().read().decode(), format="trix")


@pytest.fixture
def register(monkeypatch):
    # `plugin.register` writes into this registry, which the fixture puts back.
    monkeypatch.setattr(plugin, "_plugins", dict(plugin._plugins))

    def add(name, parser):
        plugin.register(name, Parser, __name__, parser.__name__)

    return add


def quads(graph):
    """Rows with blank nodes as one mark: each document here has at most one."""

    def text(term):
        return "_" if isinstance(term, BNode) else str(term), type(term).__name__

    if not isinstance(graph, ReferenceDataset):
        return sorted(tuple(map(text, row)) for row in graph)
    return sorted(
        (*map(text, (s, p, o)), str(DEFAULT if g is None else getattr(g, "identifier", g)))
        for s, p, o, g in graph.quads()
    )


def outcome(make, *, seeded=False, **arguments):
    graph = make()
    if seeded:
        graph.add(OLD)
        if isinstance(graph, ReferenceDataset):
            graph.get_context(G).add(OLD)
    assert graph.parse(**arguments) is graph
    return quads(graph), sorted((p, str(n)) for p, n in graph.namespaces())


PAIRS = [(ReferenceGraph, Graph), (ReferenceDataset, Dataset)]


@pytest.mark.parametrize(("reference", "turbo"), PAIRS, ids=["graph", "dataset"])
@pytest.mark.parametrize("name", DOCUMENTS)
def test_every_input_reads_as_rdflib_reads_it(reference, turbo, name, tmp_path):
    document = DOCUMENTS[name]
    path = tmp_path / f"document.{name}"
    path.write_text(document, encoding="utf-8")
    inputs = {
        "str": lambda: {"data": document},
        "bytes": lambda: {"data": document.encode()},
        "source bytes": lambda: {"source": document.encode()},
        "path": lambda: {"source": path},
        "location": lambda: {"location": str(path)},
        "binary": lambda: {"source": BytesIO(document.encode())},
        "text": lambda: {"source": StringIO(document)},
        "file": lambda: {"file": path.open("rb")},
        "publicID": lambda: {"data": document, "publicID": EX + "base"},
        "InputSource": lambda: {"source": StringInputSource(document)},
        "option": lambda: {"data": document, "skolemize": True},
    }
    for how, arguments in inputs.items():
        expected = outcome(reference, format=name, **arguments())
        assert outcome(turbo, format=name, **arguments()) == expected, how


def test_trix_is_found_by_media_type_and_file_extension(tmp_path):
    path = tmp_path / "document.trix"
    path.write_text(DOCUMENTS["trix"], encoding="utf-8")
    expected = [(S, P, Literal("é", lang="fr"), G)]
    assert list(Dataset().parse(path).quads()) == expected
    by_type = Dataset().parse(data=DOCUMENTS["trix"], format="application/trix")
    assert list(by_type.quads()) == expected
    with path.open("rb") as file:
        assert list(Dataset().parse(file=file).quads()) == expected


@pytest.mark.parametrize("encoding", ["ISO-8859-1", "ISO-8859-15", "windows-1252", "UTF-16"])
def test_trix_is_read_in_the_encoding_that_it_declares(encoding, tmp_path):
    text = TRIX % encoding
    path = tmp_path / "document.trix"
    path.write_bytes(text.encode(encoding))
    expected = list(ReferenceDataset().parse(path).quads())
    assert expected == [(S, P, Literal("é", lang="fr"), G)]
    document = path.read_bytes()
    for arguments in ({"source": path}, {"data": document}, {"source": BytesIO(document)}):
        assert list(Dataset().parse(format="trix", **arguments).quads()) == expected
    assert list(Dataset().parse(data=text, format="trix").quads()) == expected


def test_a_patch_adds_to_and_deletes_from_the_dataset():
    expected = outcome(ReferenceDataset, seeded=True, data=PATCH, format="patch")
    actual = outcome(Dataset, seeded=True, data=PATCH, format="patch")
    assert actual == expected
    assert [row[2][0] for row in actual[0]] == ["named", "é"]
    assert ("ex", EX) in actual[1]


def test_a_patch_sees_its_own_statements():
    line = f'<{S}> <{P}> "x" .\n'
    assert not len(Dataset().parse(data=f"A {line}D {line}", format="patch"))
    assert len(Dataset().parse(data=f"D {line}A {line}", format="patch")) == 1


def test_hextuples_keep_the_default_graph_that_rdflib_empties():
    reference, turbo = ReferenceDataset(), Dataset()
    for dataset in (reference, turbo):
        dataset.add(OLD)
        dataset.parse(data=HEXT, format="hext")
    assert OLD not in reference.default_graph
    assert OLD in turbo.default_graph
    turbo.remove_graph(DEFAULT)
    assert not len(turbo.default_graph)


@pytest.mark.parametrize("turbo", [Graph, Dataset])
@pytest.mark.parametrize(
    ("name", "broken"),
    [
        ("trix", DOCUMENTS["trix"].replace("</TriX>", "<<<")),
        ("hext", HEXT + "\n<<<"),
        ("patch", PATCH + "<<<"),
        ("half", ""),
    ],
)
def test_a_failed_document_leaves_the_graph_as_it_was(turbo, name, broken, register):
    register("half", HalfWay)
    graph = turbo()
    graph.add(OLD)
    before = quads(graph), list(graph.namespaces())
    with pytest.raises(Exception) as expected:
        ReferenceDataset().parse(data=broken, format=name)
    with pytest.raises(expected.type):
        graph.parse(data=broken, format=name)
    assert (quads(graph), list(graph.namespaces())) == before


@pytest.mark.parametrize("name", DOCUMENTS)
def test_an_explicit_transaction_takes_these_formats_and_ends_with_an_error(name):
    dataset = Dataset()
    with dataset.transaction() as transaction:
        transaction.add(OLD)
        transaction.parse(data=DOCUMENTS[name], format=name)
        transaction.add((S, P, Literal("after")))
        assert not isinstance(transaction.store.backend._native, _RowBatch)
    assert (S, P, Literal("after")) in dataset
    size = len(list(dataset.quads()))
    with pytest.raises(Exception), dataset.transaction() as transaction:
        transaction.add((S, P, Literal("lost")))
        transaction.parse(data=DOCUMENTS[name] + "<<<", format=name)
    assert len(list(dataset.quads())) == size


def test_more_rows_than_one_batch():
    count = 2 * _RowBatch.SIZE + 1
    data = "".join(f'A <{S}> <{P}> "{i}" .\n' for i in range(count))
    assert len(Dataset().parse(data=data, format="patch")) == count


@pytest.mark.parametrize("make", [ReferenceGraph, Graph, ReferenceDataset, Dataset])
def test_a_user_registers_a_parser(make, register):
    register("mine", Recorder)
    register("application/x-mine", Recorder)
    source = StringInputSource("text")
    source.content_type = "application/x-mine"
    for arguments, options in (
        ({"data": "text", "format": "mine"}, {}),
        ({"data": "text", "format": "mine", "depth": 3}, {"depth": 3}),
        ({"data": "text", "format": "application/x-mine"}, {}),
        ({"source": source}, {}),
    ):
        graph = make().parse(**arguments)
        assert json.loads(graph.value(S, P)) == ["text", options]


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
@pytest.mark.parametrize(
    "name", ["turtle", "text/turtle", "nt", "nt11", "xml", "json-ld", "n3", "trig", "trix"]
)
def test_a_registered_parser_replaces_the_one_of_that_name(make, name, register):
    register(name, Recorder)
    assert json.loads(make().parse(data="text", format=name).value(S, P)) == ["text", {}]
    if name == "turtle":
        # The format of a document that says nothing about its format.
        assert json.loads(make().parse(data="text").value(S, P)) == ["text", {}]


NT = f"<{S}> <{P}> <{G}> .\n"


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
@pytest.mark.parametrize(
    "name",
    [
        "application/n-quads",
        "application/n-triples",
        "application/trig",
        "nt11",
        "ntriples",
        "text/n3",
        "text/turtle",
    ],
)
def test_media_types_and_aliases_of_rdflib(make, name):
    assert set(make().parse(data=NT, format=name)) == {(S, P, G)}
    source = StringInputSource(NT)
    source.content_type = name
    assert set(make().parse(source)) == {(S, P, G)}


class Answer(StringInputSource):
    """What RDFLib has for a URL: its representation is the address."""

    def __init__(self, text, content_type, url):
        super().__init__(text)
        self.content_type, self.url = content_type, url

    def __repr__(self):
        return self.url


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
def test_an_unknown_media_type_leaves_the_file_extension(make):
    assert len(make().parse(Answer(NT, "text/plain", EX + "document.nt"))) == 1
    with pytest.raises(plugin.PluginException, match="text/plain"):
        make().parse(Answer(NT, "text/plain", EX + "document"))


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
@pytest.mark.parametrize("name", ["nonsense", "TURTLE", "longturtle", ""])
def test_an_unknown_format_is_rdflibs_error(make, name):
    with pytest.raises(plugin.PluginException, match="No plugin registered"):
        make().parse(data=NT, format=name)


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
def test_the_format_of_an_open_file_is_its_extension(make, tmp_path):
    path = tmp_path / "document.jsonld"
    path.write_text(json.dumps({"@id": S, P: {"@id": G}}))
    with path.open("rb") as file:
        assert set(make().parse(file=file)) == {(S, P, G)}
    # A public identifier names the document and says nothing about its format.
    assert set(make().parse(data=NT, publicID=EX + "ontology.rdf")) == {(S, P, G)}


def test_this_packages_own_names_stay():
    assert len(Graph().parse(data=NT, format="nq")) == 1
    assert len(Graph().parse(data=json.dumps({"@id": S, P: 1}), format="jsonld")) == 1


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
def test_json_ld_that_is_python_data(make):
    data = {"@id": S, P: {"@id": G}}
    assert set(make().parse(data=data, format="json-ld")) == {(S, P, G)}
    assert set(make().parse(PythonInputSource(data), format="json-ld")) == {(S, P, G)}


@pytest.mark.parametrize("encoding", ["iso-8859-1", "windows-1252", "utf-16", "utf-16-le"])
def test_json_ld_in_the_encoding_that_its_source_sets(encoding):
    def source(name):
        result = InputSource()
        result.setByteStream(
            BytesIO(json.dumps({"@id": S, P: "é"}, ensure_ascii=False).encode(encoding))
        )
        result.setEncoding(name)
        return result

    for make in (ReferenceGraph, Graph):
        assert set(make().parse(source(encoding), format="json-ld")) == {(S, P, Literal("é"))}
    graph = Graph()
    for name, error in ((None, UnicodeDecodeError), ("nonsense", LookupError)):
        with pytest.raises(error):
            graph.parse(source(name), format="json-ld")
    assert not len(graph)


@pytest.mark.parametrize("make", [ReferenceDataset, Dataset])
def test_a_registered_parser_may_use_another_one(register, make):
    register("envelope", Envelope)
    graph = make()
    graph.parse(data=DOCUMENTS["trix"], format="envelope")
    assert {(str(o), g) for _, _, o, g in graph.quads()} == {("envelope", DEFAULT), ("é", G)}


def test_an_error_in_the_other_parser_drops_the_rows_of_both(register):
    register("envelope", Envelope)
    graph = Dataset()
    graph.add(OLD)
    with pytest.raises(SAXParseException):
        graph.parse(data=DOCUMENTS["trix"][:-20], format="envelope")
    assert set(graph.quads()) == {(*OLD, DEFAULT)}
