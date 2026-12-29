"""Reading and writing take time in proportion to the size of one token.

One large document is compared with eight of an eighth of its size, which hold
as much text. If the time is linear they take equally long; if it is quadratic,
the large one takes eight times as long. So the speed of the machine does not
matter, and a disturbed attempt is repeated.
"""

import io
import time

import pytest
from rdflib import BNode, Literal, URIRef
from rdflib_turbo import Dataset, Graph

from .reference_warnings import DEFAULT_CONTEXT

pytestmark = DEFAULT_CONTEXT

PARTS = 8
LARGE = 2_000_000
MOST_GROWTH = 3
ATTEMPTS = 6
# Less than this for the large document is no problem, and too short to time.
NEGLIGIBLE_SECONDS = 0.05
SUBJECT, PREDICATE = URIRef("urn:s"), URIRef("urn:p")

STATEMENT = "<urn:s> <urn:p> {} ."
XML = (
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:e:">{}</rdf:RDF>'
)
NODE = XML.format('<rdf:Description rdf:about="urn:s"><e:p>{}</e:p></rdf:Description>')
JSON = '{{"@id":"urn:s","urn:p":{}}}'


def objects(size, separator, form):
    return separator.join(form.format(number) for number in range(size // 40))


def long_then_many(long, tiny):
    """One long token, then very many tiny ones in the rest of the document."""
    return lambda size: long("x" * (size // 2)) + tiny * (size // 2 // len(tiny))


LINES = {
    "literal": lambda size: STATEMENT.format(f'"{"x" * size}"'),
    "escaped literal": lambda size: STATEMENT.format('"' + "\\n" * (size // 2) + '"'),
    "iri": lambda size: STATEMENT.format(f"<urn:{'x' * size}>"),
    "blank node label": lambda size: STATEMENT.format(f"_:{'x' * size}"),
    "comment": lambda size: f"#{'x' * size}\n{STATEMENT.format('<urn:o>')}",
    "white space": lambda size: STATEMENT.format(" " * size + "<urn:o>"),
    "long literal, then statements": long_then_many(
        lambda text: STATEMENT.format(f'"{text}"') + "\n", "<a:a><a:a><a:a>.\n"
    ),
    "long comment, then statements": long_then_many(
        lambda text: f"#{text}\n", "<a:a><a:a><a:a>.\n"
    ),
    "long comment, then comments": long_then_many(lambda text: f"#{text}\n", "#\n"),
}
TURTLE = LINES | {
    "long comment, then objects": lambda size: (
        f"#{'x' * (size // 2)}\n<urn:s> <urn:p> 1" + ",1" * (size // 4) + "."
    ),
    "long literal, then objects": lambda size: STATEMENT.format(
        f'"{"x" * (size // 2)}"' + ",1" * (size // 4)
    ),
    "long literal": lambda size: STATEMENT.format(f'"""{"x" * size}"""'),
    "objects": lambda size: STATEMENT.format(objects(size, ",", '"{}"')),
    "list": lambda size: STATEMENT.format(f"({objects(size, ' ', '{}')})"),
}
# bounded: one document for each kind of token.
DOCUMENTS = {
    "nt": LINES,
    "nquads": LINES,
    "turtle": TURTLE,
    "trig": TURTLE,
    "n3": TURTLE,
    "xml": {
        "literal": lambda size: NODE.format("x" * size),
        "escaped literal": lambda size: NODE.format("&amp;" * (size // 5)),
        "attribute": lambda size: XML.format(
            f'<rdf:Description rdf:about="urn:s" e:p="{"x" * size}"/>'
        ),
        "iri": lambda size: XML.format(
            f'<rdf:Description rdf:about="urn:{"x" * size}"><e:p/></rdf:Description>'
        ),
        "blank node label": lambda size: XML.format(
            f'<rdf:Description rdf:nodeID="{"x" * size}"><e:p/></rdf:Description>'
        ),
        "comment": lambda size: NODE.format(f"<!--{'x' * size}-->v"),
        "white space": lambda size: XML.format(
            " " * size + '<rdf:Description rdf:about="urn:s"><e:p/></rdf:Description>'
        ),
        "objects": lambda size: XML.format(
            '<rdf:Description rdf:about="urn:s">'
            + objects(size, "", "<e:p>{}</e:p>")
            + "</rdf:Description>"
        ),
        "xml literal": lambda size: XML.format(
            '<rdf:Description rdf:about="urn:s"><e:p rdf:parseType="Literal">'
            + "x" * size
            + "</e:p></rdf:Description>"
        ),
        "long comment, then elements": lambda size: XML.format(
            f'<!--{"x" * (size // 2)}--><rdf:Description rdf:about="urn:s">'
            + "<e:p/>" * (size // 12)
            + "</rdf:Description>"
        ),
        "long literal, then elements": lambda size: XML.format(
            f'<rdf:Description rdf:about="urn:s"><e:p>{"x" * (size // 2)}</e:p>'
            + "<e:p/>" * (size // 12)
            + "</rdf:Description>"
        ),
        "long comment, then comments": lambda size: NODE.format(
            f"<!--{'x' * (size // 2)}-->" + "<!---->" * (size // 14)
        ),
        "long comment, then references": lambda size: NODE.format(
            f"<!--{'x' * (size // 2)}-->" + "&lt;" * (size // 8)
        ),
    },
    "json-ld": {
        "literal": lambda size: JSON.format(f'"{"x" * size}"'),
        "escaped literal": lambda size: JSON.format('"' + "\\n" * (size // 2) + '"'),
        "iri": lambda size: JSON.format(f'{{"@id":"urn:{"x" * size}"}}'),
        "unicode escapes": lambda size: JSON.format('"' + "\\u00e9" * (size // 6) + '"'),
        "name": lambda size: f'{{"@id":"urn:s","urn:{"x" * size}":1}}',
        "escaped name": lambda size: '{"@id":"urn:s","urn:' + "\\u00e9" * (size // 6) + '":1}',
        "ignored string": lambda size: f'{{"@id":"urn:s","urn:p":1,"x":"{"x" * size}"}}',
        "json literal": lambda size: JSON.format(f'{{"@type":"@json","@value":"{"x" * size}"}}'),
        "blank node label": lambda size: JSON.format(f'{{"@id":"_:{"x" * size}"}}'),
        "white space": lambda size: JSON.format(" " * size + "1"),
        "objects": lambda size: JSON.format(f"[{objects(size, ',', chr(34) + '{}' + chr(34))}]"),
        "list": lambda size: JSON.format(f'{{"@list":[{objects(size, ",", "{}")}]}}'),
        "long literal, then objects": lambda size: JSON.format(
            f'["{"x" * (size // 2)}"' + ",1" * (size // 4) + "]"
        ),
        "long ignored string, then objects": lambda size: (
            f'{{"@id":"urn:s","x":"{"x" * (size // 2)}","urn:p":[1' + ",1" * (size // 4) + "]}"
        ),
        "long white space, then objects": lambda size: JSON.format(
            " " * (size // 2) + "[1" + ",1" * (size // 4) + "]"
        ),
    },
}
READING = [(syntax, token) for syntax, documents in DOCUMENTS.items() for token in documents]
# bounded: one graph for each kind of term.
TERMS = {
    "literal": lambda size: [Literal("x" * size)],
    "escaped literal": lambda size: [Literal('&"\\\n' * (size // 4))],
    "iri": lambda size: [URIRef(f"urn:{'x' * size}")],
    "blank node label": lambda size: [BNode("x" * size)],
    "objects": lambda size: [Literal(str(number)) for number in range(size // 40)],
}


def seconds(work, times):
    start = time.process_time()
    for _ in range(times):
        work()
    return time.process_time() - start


def assert_linear(operation):
    """`operation` takes a size and returns the work to time."""
    large, small = operation(LARGE), operation(LARGE // PARTS)
    growth = []
    for _ in range(ATTEMPTS):
        whole = seconds(large, 1)
        if whole < NEGLIGIBLE_SECONDS:
            return
        parts = seconds(small, PARTS)
        if whole < MOST_GROWTH * parts:
            return
        growth.append(whole / max(parts, 1e-9))
    raise AssertionError(f"one large document took {min(growth):.1f} times as long as its parts")


@pytest.mark.parametrize(("syntax", "token"), READING)
def test_reading_takes_linear_time(syntax, token):
    def operation(size):
        document = DOCUMENTS[syntax][token](size)
        return lambda: Dataset().parse(data=document, format=syntax)

    assert_linear(operation)


class SmallReads(io.RawIOBase):
    """A source that gives a few bytes at a time, like a network connection."""

    # RDFLib asks every file object for it.
    name = "document"

    def __init__(self, document):
        self.rest = io.BytesIO(document)

    def readable(self):
        return True

    def readinto(self, buffer):
        return self.rest.readinto(memoryview(buffer)[:1_000])


@pytest.mark.parametrize("syntax", DOCUMENTS)
def test_small_reads_take_linear_time(syntax):
    def operation(size):
        document = DOCUMENTS[syntax]["literal"](size).encode()
        return lambda: Dataset().parse(file=SmallReads(document), format=syntax)

    assert_linear(operation)


@pytest.mark.parametrize("syntax", ("nt", "nquads", "turtle", "trig", "xml", "json-ld"))
@pytest.mark.parametrize("token", TERMS)
def test_writing_takes_linear_time(syntax, token):
    def operation(size):
        graph = Dataset() if syntax in ("nquads", "trig") else Graph()
        for term in TERMS[token](size):
            graph.add((SUBJECT, PREDICATE, term))
        return lambda: graph.serialize(format=syntax)

    assert_linear(operation)
