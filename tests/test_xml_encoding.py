"""RDF/XML is read in the encoding that it is in, as RDFLib reads a file."""

import codecs
import io
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest
import rdflib
from rdflib import RDF, Literal, URIRef
from rdflib.compare import isomorphic
from rdflib.parser import FileInputSource, InputSource, StringInputSource
from rdflib_turbo import Dataset, Graph, Store
from rdflib_turbo._native import NativeStore

BODY = (
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">'
    '<rdf:Description rdf:about="urn:s"><e:p>é</e:p></rdf:Description></rdf:RDF>'
)
# Text of each encoding's own, in every place where a document has text.
RICH = """<?xml version="1.0" encoding="{name}"?>
<!DOCTYPE rdf:RDF [<!ENTITY own "{text}">]>
<!-- {text} -->
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:{text}:"
 xmlns:{letter}="urn:{letter}:">
 <?target {text}?>
 <rdf:Description rdf:about="http://example.org/{text}" e:a="{text}&own;">
  <e:{letter}>{text}&#8364;</e:{letter}>
  <{letter}:p rdf:resource="#{text}"/>
  <e:x rdf:parseType="Literal"><b a="{text}">{text}<!-- {text} --></b></e:x>
  <e:c><![CDATA[{text}]]></e:c>
 </rdf:Description>
</rdf:RDF>
"""
RICH_CASES = [
    ("UTF-8", "utf-8", "é€😀"),
    ("UTF-16", "utf-16", "é€😀"),
    ("UTF-16", "utf-16-le", "é€😀"),
    ("UTF-16BE", "utf-16-be", "é€😀"),
    ("US-ASCII", "ascii", "plain"),
    ("ISO-8859-1", "iso-8859-1", "éÃ©ÿ"),
    ("ISO-8859-2", "iso-8859-2", "łéÁ"),
    ("ISO-8859-5", "iso-8859-5", "Жук"),
    ("ISO-8859-7", "iso-8859-7", "λόγος"),
    ("ISO-8859-9", "iso-8859-9", "ığş"),
    ("ISO-8859-15", "iso-8859-15", "éœŸ"),
    ("windows-1250", "cp1250", "łéÁ"),
    ("windows-1251", "cp1251", "Жук"),
    ("Windows-1252", "cp1252", "éœŸ"),
    ("KOI8-R", "koi8-r", "Жук"),
    ("macintosh", "mac-roman", "éœŸ"),
    # Python has these, the codec does not.
    ("cp437", "cp437", "éß"),
    ("IBM850", "cp850", "éß"),
    ("hp-roman8", "hp-roman8", "éß"),
    ("ISO8859_15", "iso-8859-15", "éœŸ"),
]
MARKS = {"utf-16-le": codecs.BOM_UTF16_LE, "utf-16-be": codecs.BOM_UTF16_BE}


def declared(name):
    return f'<?xml version="1.0" encoding="{name}"?>{BODY}'


def read(source=None, *, graph=None, **options):
    """The objects of the document, or the graph that an error left alone."""
    graph = Graph() if graph is None else graph
    before = len(graph)
    try:
        graph.parse(source, format=options.pop("format", "xml"), **options)
    except BaseException:
        assert len(graph) == before
        raise
    return list(graph.objects())


def statements(graph):
    """The statements as RDFLib has them, which normalizes XML literals."""
    found = rdflib.Graph()
    for subject, predicate, value in graph:
        if isinstance(value, Literal) and value.datatype == RDF.XMLLiteral:
            value = Literal(str(value), datatype=RDF.XMLLiteral)
        found.add((subject, predicate, value))
    return found


def input_source(document, encoding=None):
    source = InputSource()
    source.setByteStream(io.BytesIO(document))
    if encoding is not None:
        source.setEncoding(encoding)
    return source


@pytest.mark.parametrize(
    "declaration",
    [
        "",
        '<?xml version="1.0"?>',
        '<?xml version="1.0" encoding="UTF-8"?>',
        "<?xml version='1.0'\n\tencoding = 'utf-8' standalone='yes' ?>",
        # Only an XML declaration names the encoding.
        '<?xml-stylesheet href="a" encoding="ISO-8859-1"?>',
        '<!-- <?xml version="1.0" encoding="ISO-8859-1"?> -->',
    ],
)
@pytest.mark.parametrize("mark", ("", "\ufeff"))
@pytest.mark.parametrize("as_bytes", (False, True))
def test_utf_8_is_read(declaration, mark, as_bytes):
    text = mark + declaration + BODY
    assert read(data=text.encode() if as_bytes else text) == [Literal("é")]


@pytest.mark.parametrize("name", ("ISO-8859-1", "UTF-16", "US-ASCII", "GB18030", "cp437", "x-none"))
@pytest.mark.parametrize("mark", ("", "\ufeff"))
def test_text_is_decoded_already(name, mark):
    text = mark + declared(name)
    assert read(data=text) == [Literal("é")]
    assert read(io.StringIO(text)) == [Literal("é")]
    store = Store()
    store.parse(data=text, format="xml")
    assert '"é"' in store.serialize()


@pytest.mark.parametrize("name", ("", "437", "ISO_8859-1:1987", "a b"))
@pytest.mark.parametrize("mark", ("", "\ufeff"))
def test_a_declaration_without_a_real_name_is_an_error(name, mark):
    """Also where the name does not count."""
    text = mark + declared(name)
    for source in (io.StringIO(text), text.encode(), input_source(text.encode(), "utf-8")):
        with pytest.raises(Exception):
            rdflib.Graph().parse(source, format="xml")
        with pytest.raises(ValueError):
            read(source)


@pytest.mark.parametrize(("name", "codec", "text"), RICH_CASES)
@pytest.mark.parametrize("mark", (False, True))
def test_every_place_with_text_is_decoded(name, codec, text, mark, tmp_path):
    letter = next(character for character in text if character.isalpha())
    document = RICH.format(name=name, text=text, letter=letter)
    if codec == "ascii":
        encoded = document.encode(codec)
    else:
        encoded = document.encode(codec, "xmlcharrefreplace")
    if mark:
        if codec not in MARKS:
            pytest.skip("no byte order mark, or one already")
        encoded = MARKS[codec] + encoded
    path = tmp_path / "document.rdf"
    path.write_bytes(encoded)
    expected = rdflib.Graph().parse(path, format="xml", publicID="http://example.org/")
    assert len(expected) == 5
    options = {"format": "xml", "publicID": "http://example.org/"}
    for graph in (
        Graph().parse(path, **options),
        Graph().parse(data=encoded, **options),
        Graph().parse(io.BytesIO(encoded), **options),
        Dataset().parse(data=encoded, **options).default_graph,
    ):
        assert isomorphic(statements(graph), statements(expected))
        assert (letter, URIRef(f"urn:{letter}:")) in set(graph.namespaces())


@pytest.mark.parametrize(
    "codec", ("iso-8859-1", "iso-8859-15", "cp1252", "cp1251", "koi8-u", "cp437")
)
def test_every_byte_is_the_character_that_rdflib_reads(codec, tmp_path):
    path = tmp_path / "document.rdf"
    before, after = declared(codec).encode(codec, "replace").split(b">", 1)
    start, end = after.split(b"<e:p>")
    end = end[end.index(b"</e:p>") :]
    for byte in range(0x80, 0x100):
        path.write_bytes(before + b">" + start + b"<e:p>" + bytes([byte]) + end)
        try:
            expected = list(rdflib.Graph().parse(path, format="xml").objects())
        except Exception:
            with pytest.raises(ValueError):
                read(path)
        else:
            assert read(path) == expected, hex(byte)


@pytest.mark.parametrize("name", ("ISO-8859-1", "Windows-1252", "cp437"))
def test_every_route_reads_the_declared_encoding(name, tmp_path):
    document = declared(name).encode(name)
    path = tmp_path / "document.rdf"
    path.write_bytes(document)
    expected = [Literal("é")]
    assert read(path) == read(str(path)) == read(location=str(path)) == expected
    assert read(path, format=None) == expected
    with path.open("rb") as file:
        assert read(file=file, format=None) == expected
    with path.open("rb") as file:
        assert read(file=file) == expected
    with path.open("rb") as file:
        assert read(file) == expected
    with path.open(encoding=name) as file:
        assert read(file=file) == expected
    assert read(io.BytesIO(document), format="application/rdf+xml") == expected
    assert read(data=document) == read(document) == read(data=bytearray(document)) == expected
    assert read(input_source(document)) == expected
    # What the caller says outranks the declaration, and text was decoded.
    assert read(StringInputSource(document, name)) == expected
    assert read(FileInputSource(path.open("rb"), encoding=name)) == expected
    for options in ({"data": document}, {"source": path}):
        direct, staged = Store(), Store()
        direct.parse(format="xml", **options)
        with staged.transaction() as transaction:
            transaction.parse(format="xml", **options)
        assert '"é"' in direct.serialize() and '"é"' in staged.serialize()


def test_a_caller_defined_graph_reads_the_same_bytes():
    class Mine(Graph):
        pass

    document = declared("ISO-8859-1").encode("latin-1")
    assert read(data=document, graph=Mine()) == read(document, graph=Mine()) == [Literal("é")]
    with pytest.raises(ValueError, match="exactly one"):
        read(document, data=document, graph=Mine())


UTF_8_NAMES = ("utf8", "UTF8", "utf_8", "U8", "cp65001", "utf-8-sig", "UTF-8", "utf-8")


@pytest.mark.parametrize("name", UTF_8_NAMES)
@pytest.mark.parametrize("mark", [b"", codecs.BOM_UTF8])
def test_utf_8_is_read_by_any_name(name, mark, tmp_path):
    document = mark + declared(name).encode()
    path = tmp_path / "document.rdf"
    path.write_bytes(document)
    expected = list(rdflib.Graph().parse(data=document, format="xml").objects())
    assert read(data=document) == read(document) == read(path) == expected == [Literal("é")]
    assert read(input_source(mark + BODY.encode(), name)) == expected
    stored = Store()
    stored.parse(data=document, format="xml")
    assert '"é"' in stored.serialize()


@pytest.mark.parametrize("name", ("us_ascii", "x-none", "utf_7"))
def test_other_names_with_underscores_are_no_utf_8(name):
    with pytest.raises(ValueError):
        read(data=declared(name).encode())


@pytest.mark.parametrize("name", UTF_8_NAMES)
@pytest.mark.parametrize("mark", [b"", codecs.BOM_UTF8])
def test_a_caller_defined_graph_reads_utf_8_by_any_name(name, mark):
    """RDFLib's parser knows no "utf8", but RDFLib takes given bytes for UTF-8."""

    class Mine(Graph):
        pass

    document = mark + declared(name).encode()
    assert read(data=document, graph=Mine()) == [Literal("é")]
    assert list(rdflib.Graph().parse(data=document, format="xml").objects()) == [Literal("é")]


def test_a_caller_defined_graph_refuses_an_unknown_name():
    """As RDFLib refuses a file with these bytes, and nothing is read."""

    class Mine(Graph):
        pass

    document = declared("x-none").encode()
    with pytest.raises(Exception, match="unknown encoding") as expected:
        rdflib.Graph().parse(io.BytesIO(document), format="xml")
    graph = Mine()
    with pytest.raises(type(expected.value), match="unknown encoding"):
        graph.parse(data=document, format="xml")
    assert len(graph) == 0


@pytest.mark.parametrize("charset", ("", "; charset=utf-8", "; charset=iso-8859-1"))
def test_a_response_is_read_as_the_document_declares(charset):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Type", "application/rdf+xml" + charset)
            self.end_headers()
            self.wfile.write(declared("ISO-8859-1").encode("latin-1"))

        def log_message(self, *_):
            pass

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/document"
            assert list(rdflib.Graph().parse(url).objects()) == [Literal("é")]
            assert read(url, format=None) == read(url) == [Literal("é")]
        finally:
            server.shutdown()
            thread.join()


@pytest.mark.parametrize(
    ("given", "codec", "name"),
    [
        ("iso-8859-1", "latin-1", "UTF-8"),
        ("windows-1252", "cp1252", "x-none"),
        ("cp437", "cp437", "UTF-8"),
        ("utf-8", "utf-8", "ISO-8859-1"),
        ("utf-16", "utf-16-le", "UTF-8"),
        # The parser of RDFLib looks at the first bytes nevertheless.
        ("iso-8859-1", "utf-8-sig", "UTF-8"),
        ("utf-8", "utf-16-be", "ISO-8859-1"),
    ],
)
def test_the_encoding_of_an_input_source_outranks_the_declaration(given, codec, name):
    document = declared(name).encode(codec)
    expected = rdflib.Graph().parse(input_source(document, given), format="xml")
    assert list(expected.objects()) == [Literal("é")]
    assert read(input_source(document, given)) == [Literal("é")]


@pytest.mark.parametrize("given", ("x-none", "cp037", "utf-7"))
def test_an_unknown_encoding_of_an_input_source_is_an_error(given):
    with pytest.raises(ValueError, match=f"unsupported character encoding {given}"):
        read(input_source(BODY.encode(), given))


@pytest.mark.parametrize("codec", tuple(MARKS))
@pytest.mark.parametrize("mark", (False, True))
@pytest.mark.parametrize("start", ("", '<?xml version="1.0"?>', "<!-- a -->", "\n"))
def test_utf_16_needs_no_declaration(codec, mark, start):
    document = (MARKS[codec] if mark else b"") + (start + BODY).encode(codec)
    expected = rdflib.Graph().parse(io.BytesIO(document), format="xml")
    assert read(data=document) == list(expected.objects()) == [Literal("é")]


REFUSED = {
    "unknown name": declared("x-none").encode(),
    "empty name": declared("").encode(),
    "not a page of ASCII": declared("cp037").encode(),
    "not a text encoding": declared("rot13").encode(),
    "undefined in the encoding": declared("cp1252").encode("cp1252").replace(b"\xe9", b"\x81"),
    "undefined in the page": declared("cp857").encode("cp857").replace(b"\x82", b"\xd5"),
    "not ASCII": declared("US-ASCII").encode("latin-1"),
    "half a character": BODY.encode("utf-16") + b"<",
    "half a pair": BODY.replace("é", "\ud800").encode("utf-16", "surrogatepass"),
    "UTF-16 that says UTF-8": declared("UTF-8").encode("utf-16"),
    "UTF-16 without mark that says UTF-8": declared("UTF-8").encode("utf-16-le"),
    "UTF-16 of the other order": declared("UTF-16BE").encode("utf-16-le"),
    "bytes that say UTF-16": declared("UTF-16").encode(),
    "UTF-32": declared("UTF-32").encode("utf-32"),
    # RDFLib reads this one as ISO-8859-1, and gives other text than was meant.
    "mark of UTF-8 that says ISO-8859-1": codecs.BOM_UTF8 + declared("ISO-8859-1").encode(),
}


@pytest.mark.parametrize("name", REFUSED)
def test_a_document_that_cannot_be_decoded_is_an_error(name, tmp_path):
    document = REFUSED[name]
    path = tmp_path / "document.rdf"
    path.write_bytes(document)
    if not name.startswith("mark"):
        with pytest.raises(Exception):
            rdflib.Graph().parse(path, format="xml")
    filled = Graph()
    filled.parse(data="<urn:a> <urn:b> <urn:c>.")
    for source in (path, document, io.BytesIO(document)):
        with pytest.raises(ValueError) as caught:
            read(source, graph=filled)
        assert not isinstance(caught.value, UnicodeError)


@pytest.mark.parametrize("start", ("", '<?xml version="1.0" encoding="UTF-8"?>', "\ufeff"))
@pytest.mark.parametrize("broken", ("", "<"))
def test_invalid_utf_8_is_the_error_of_python(start, broken, tmp_path):
    """Also where the document has a syntax error before the wrong bytes."""
    document = (start + broken + BODY).encode().replace("é".encode(), b"\xe9")
    with pytest.raises(UnicodeDecodeError) as expected:
        document.decode("utf-8")
    path = tmp_path / "document.rdf"
    path.write_bytes(document)
    store = Store()
    for parse in (
        lambda: read(path),
        lambda: read(data=document),
        lambda: store.parse(path, format="xml"),
        lambda: store.parse(data=document, format="xml"),
    ):
        with pytest.raises(UnicodeDecodeError) as caught:
            parse()
        assert caught.value.args == expected.value.args
    assert len(store) == 0


@pytest.mark.parametrize("name", ("US-ASCII", "UTF-8", "cp857"))
def test_a_decoding_error_dooms_the_transaction(name):
    document = declared(name).encode("utf-8").replace("é".encode(), b"\xd5")
    store = Store()
    with pytest.raises(RuntimeError, match=r"closed|failed"):
        with store.transaction() as transaction:
            transaction.parse(data="<urn:a> <urn:b> <urn:c>.")
            with pytest.raises(ValueError):
                transaction.parse(data=document, format="xml")
    assert len(store) == 0


@pytest.mark.parametrize("syntax", ["turtle", "n3"])
def test_other_syntaxes_are_utf_8(syntax):
    native = NativeStore()
    native.load('<urn:s> <urn:p> "é".'.encode(), syntax)
    with pytest.raises(UnicodeDecodeError):
        native.load('<urn:s> <urn:p> "é".'.encode("latin-1"), syntax)
    assert len(native) == 1
    for name in (syntax, "nt", "json-ld"):
        with pytest.raises(UnicodeDecodeError):
            read(data=b'"\xe9"', format=name)
