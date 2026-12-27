"""RDF/XML is read as UTF-8. Another encoding is an error, never other text."""

import codecs

import pytest
from rdflib import Literal
from rdflib_turbo import Graph

DOCUMENT = (
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">'
    '<rdf:Description rdf:about="urn:s"><e:p>é</e:p></rdf:Description></rdf:RDF>'
)
OTHER = ("ISO-8859-1", "windows-1252", "UTF-16", "utf-16le", "US-ASCII", "GB18030", "x-none", "")


def parse(data):
    graph = Graph()
    try:
        graph.parse(data=data, format="xml")
    finally:
        assert len(graph) in (0, 1)
    return list(graph.objects())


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
    text = mark + declaration + DOCUMENT
    assert parse(text.encode() if as_bytes else text) == [Literal("é")]


@pytest.mark.parametrize("encoding", OTHER)
@pytest.mark.parametrize("start", ("", "\ufeff", "\n", "<!-- a -->"))
@pytest.mark.parametrize("quote", ("'", '"'))
@pytest.mark.parametrize("as_bytes", (False, True))
def test_a_declaration_of_another_encoding_is_refused(encoding, start, quote, as_bytes):
    """The bytes are UTF-8, and must not be decoded as something else."""
    text = f"{start}<?xml version={quote}1.0{quote} encoding={quote}{encoding}{quote}?>{DOCUMENT}"
    with pytest.raises(ValueError, match=r"line \d, byte \d+: unsupported RDF/XML construct"):
        parse(text.encode() if as_bytes else text)


@pytest.mark.parametrize("name", ("ISO-8859-1", "windows-1252"))
def test_bytes_that_are_not_utf_8_are_refused(name):
    document = f'<?xml version="1.0" encoding="{name}"?>{DOCUMENT}'
    with pytest.raises(UnicodeDecodeError):
        parse(document.encode(name))


@pytest.mark.parametrize("name", ("utf-16-le", "utf-16-be"))
def test_utf_16_is_refused(name):
    """Without a mark these bytes are UTF-8 with many NUL characters."""
    document = DOCUMENT.replace("é", "e").encode(name)
    with pytest.raises(ValueError, match="Parser error at line 1"):
        parse(document)
    mark = codecs.BOM_UTF16_LE if name == "utf-16-le" else codecs.BOM_UTF16_BE
    with pytest.raises(UnicodeDecodeError):
        parse(mark + document)
