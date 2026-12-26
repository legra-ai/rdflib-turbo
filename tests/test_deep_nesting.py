"""Deeply nested input raises an ordinary exception, never a crash of the process.

The recursive parsers of earlier releases overflowed the native stack, which kills
the interpreter. Every case therefore runs in a process of its own.
"""

import subprocess
import sys

import pytest
import rdflib_turbo

SCRIPT = """
import sys
import rdflib_turbo

data = sys.stdin.read()
dataset = rdflib_turbo.Dataset()
try:
    dataset.parse(data=data, format=sys.argv[1])
except Exception as error:
    print(type(error).__name__, len(dataset))
else:
    print("parsed", len(dataset))
"""


def triple_term_line(depth):
    return f"<urn:s> <urn:p> {'<<( <urn:s> <urn:p> ' * depth}<urn:o>{' )>>' * depth} .\n"


def triple_term_turtle(depth):
    return f"PREFIX : <urn:>\n:s :p {'<<( :s :p ' * depth}1{' )>>' * depth} .\n"


def nested_turtle(opening, closing):
    return lambda depth: f"PREFIX : <urn:>\n:s :p {opening * depth}1{closing * depth} .\n"


XML_START = (
    '<rdf:RDF rdf:version="1.2" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"'
    ' xmlns:e="urn:e:">'
)


def triple_term_xml(depth):
    opening = '<rdf:Description rdf:about="urn:s"><e:p rdf:parseType="Triple">'
    closing = "</e:p></rdf:Description>"
    innermost = '<rdf:Description rdf:about="urn:s" e:p="v"/>'
    return f"{XML_START}{opening * depth}{innermost}{closing * depth}</rdf:RDF>"


def nested_xml(depth):
    opening, closing = "<rdf:Description><e:p>", "</e:p></rdf:Description>"
    return f"{XML_START}{opening * depth}v{closing * depth}</rdf:RDF>"


# bounded: one entry for each syntax and nesting construct.
DOCUMENTS = {
    ("nt", "triple term"): triple_term_line,
    ("nquads", "triple term"): triple_term_line,
    ("turtle", "triple term"): triple_term_turtle,
    ("trig", "triple term"): triple_term_turtle,
    ("xml", "triple term"): triple_term_xml,
}


@pytest.mark.parametrize("depth", (2_000, 5_000, 20_000))
@pytest.mark.parametrize(("syntax", "construct"), DOCUMENTS)
def test_deep_nesting_raises_and_stores_nothing(syntax, construct, depth):
    result = subprocess.run(
        [sys.executable, "-c", SCRIPT, syntax],
        input=DOCUMENTS[syntax, construct](depth),
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert result.returncode == 0, result.stderr[-2_000:]
    assert result.stdout.split() == ["TripleTermNestingError", "0"]


# bounded: one entry for each JSON-LD construct that nests.
JSON_LD = {
    "object": ('{"urn:p":', "}"),
    "list": ('{"urn:p":{"@list":[', "]}}"),
}


@pytest.mark.parametrize("depth", (2_000, 5_000, 20_000))
@pytest.mark.parametrize("construct", JSON_LD)
def test_deep_json_ld_raises_and_stores_nothing(construct, depth):
    opening, closing = JSON_LD[construct]
    result = subprocess.run(
        [sys.executable, "-c", SCRIPT, "json-ld"],
        input=f"{opening * depth}1{closing * depth}",
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert result.returncode == 0, result.stderr[-2_000:]
    # As for other syntax errors.
    assert result.stdout.split() == ["ValueError", "0"]


# bounded: one entry for each syntax and construct that nests without a limit,
# with the number of statements for each level and for the innermost value.
UNLIMITED = {
    ("turtle", "list"): (nested_turtle("(", ")"), 2, 1),
    ("turtle", "property list"): (nested_turtle("[ :p ", " ]"), 1, 1),
    ("trig", "list"): (nested_turtle("(", ")"), 2, 1),
    ("xml", "element"): (nested_xml, 1, 0),
}


@pytest.mark.parametrize(("syntax", "construct"), UNLIMITED)
def test_constructs_without_a_limit_nest_deeply(syntax, construct):
    document, per_level, innermost = UNLIMITED[syntax, construct]
    result = subprocess.run(
        [sys.executable, "-c", SCRIPT, syntax],
        input=document(20_000),
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert result.returncode == 0, result.stderr[-2_000:]
    assert result.stdout.split() == ["parsed", str(20_000 * per_level + innermost)]


def test_reified_triples_nest_as_deeply_as_triple_terms():
    reified = nested_turtle("<< :s :p ", " >>")
    for syntax in ("turtle", "trig"):
        dataset = rdflib_turbo.Dataset()
        dataset.parse(data=reified(32), format=syntax)
        assert len(dataset) == 33
        with pytest.raises(rdflib_turbo.TripleTermNestingError):
            rdflib_turbo.Dataset().parse(data=reified(33), format=syntax)


def test_json_ld_nests_512_levels():
    def document(levels):
        return '{"urn:p":' + "[" * (levels - 1) + "1" + "]" * (levels - 1) + "}"

    assert len(rdflib_turbo.Graph().parse(data=document(512), format="json-ld")) == 1
    with pytest.raises(ValueError, match="512 levels"):
        rdflib_turbo.Graph().parse(data=document(513), format="json-ld")
