"""IRI, BNODE, STRDT, STRLANG, hashes and LANGMATCHES with the arguments RDFLib accepts.

Every expected value is that of RDFLib 7.6.0 on its own, except where a text contains a
space: RDFLib returns an IRI or datatype that no format can hold. SPARQL 1.1 has an error
for these arguments; section 17.6 allows a value instead. Where a W3C test wants the
error, RDFLib fails that test and rdflib-turbo does not follow it.
"""

import pytest
from rdflib_turbo import BNode, Graph, Literal, URIRef

XSD = "http://www.w3.org/2001/XMLSchema#"


def value(expression, base=""):
    try:
        rows = list(Graph().query(f"{base} PREFIX xsd: <{XSD}> SELECT ({expression} AS ?v) {{}}"))
    except ValueError:  # RDFLib raises it for a language tag that is not valid.
        return None
    return rows[0][0] if rows else None


@pytest.mark.parametrize(
    ("argument", "text"),
    [
        ('"abc"', "abc"),
        ('""', ""),
        ('"#x"', "#x"),
        ('"a"@en', "a"),
        ("12", "12"),
        ("1.50", "1.50"),
        ("true", "true"),
        ('"01"^^xsd:integer', "01"),
        ('"2020-01-01"^^xsd:date', "2020-01-01"),
        ('"04:05:06"^^xsd:time', "04:05:06"),
        ('"http://a/b"^^xsd:anyURI', "http://a/b"),
        ("<http://a/b>", "http://a/b"),
    ],
)
def test_iri_of_any_literal(argument, text):
    for function in ("IRI", "URI"):
        found = value(f"{function}({argument})")
        assert isinstance(found, URIRef)
        assert str(found) == text


def test_iri_with_a_base():
    base = "BASE <http://b/d/e>"
    assert value('IRI("x"@en)', base) == URIRef("http://b/d/x")
    assert value("IRI(12)", base) == URIRef("http://b/d/12")


@pytest.mark.parametrize("expression", ["IRI(BNODE())", "BNODE(<urn:a>)", "MD5(1)"])
def test_no_literal_is_an_error(expression):
    assert value(expression) is None


@pytest.mark.parametrize("expression", ['IRI("a b")', 'STRDT("a", "a b")'])
def test_a_text_that_is_no_iri_is_an_error(expression):
    assert value(expression) is None


@pytest.mark.parametrize("argument", ["12", "true", '"a"@en', '"a b"', '""', '"x"^^<urn:t>'])
def test_a_blank_node_of_any_literal(argument):
    assert isinstance(value(f"BNODE({argument})"), BNode)
    assert value(f"BNODE({argument}) = BNODE({argument})") == Literal(True)


@pytest.mark.parametrize(
    ("first", "second"),
    [("12", '"12"'), ("12", "13"), ('"a"', '"a"@en'), ('"a b"', '"a c"')],
)
def test_different_literals_give_different_blank_nodes(first, second):
    assert value(f"BNODE({first}) = BNODE({second})") == Literal(False)


@pytest.mark.parametrize(
    ("arguments", "text", "datatype"),
    [
        ('"a", "http://a/type"', "a", "http://a/type"),
        ('"a", <urn:t>', "a", "urn:t"),
        ('"a"^^xsd:string, <urn:t>', "a", "urn:t"),
        ('"a", 1', "a", "1"),
        ('"a", ""', "a", ""),
    ],
)
def test_strdt(arguments, text, datatype):
    found = value(f"STRDT({arguments})")
    assert (str(found), str(found.datatype or "")) == (text, datatype)


@pytest.mark.parametrize(
    ("language", "expected"),
    [('"nl"', "nl"), ('"nl"@en', "nl"), ('"EN-us"', "en-us"), ("true", "true")],
)
def test_strlang(language, expected):
    found = value(f'STRLANG("a", {language})')
    assert (str(found), found.language) == ("a", expected)


@pytest.mark.parametrize("arguments", ['"a"@en', "12", "true", "<urn:a>"])
def test_strdt_of_no_plain_text_is_an_error(arguments):
    """The W3C tests strdt01 and strdt03-rdf11 of SPARQL 1.1."""
    assert value(f"STRDT({arguments}, <urn:t>)") is None


def test_strlang_with_an_empty_language_is_an_error():
    """The W3C test lang-basedir/strlang of SPARQL 1.2."""
    assert value('STRLANG("a", "")') is None


@pytest.mark.parametrize("arguments", ['"a", 12', '"a", "en us"', '"a"@en, "nl"', '1, "nl"'])
def test_strlang_errors(arguments):
    assert value(f"STRLANG({arguments})") is None


def test_hashes_and_langmatches_accept_a_tagged_text():
    for function in ("MD5", "SHA1", "SHA256", "SHA384", "SHA512"):
        assert value(f'{function}("a"@en)') == value(f'{function}("a")') is not None
    assert value('LANGMATCHES("en-US"@en, "EN"@en)') == Literal(True)
    assert value('LANGMATCHES("nl"@en, "en")') == Literal(False)
    assert value('LANGMATCHES(""@en, "*")') == Literal(False)


@pytest.mark.parametrize("label", ["urn:x:a", "a b", "a>", "", "é", "1.", "a"])
def test_a_node_made_from_any_label_can_be_saved_and_read(label):
    graph = Graph().parse(data="<urn:a> <urn:p> 1 . <urn:b> <urn:p> 2 .", format="turtle")
    where = f'{{ ?s <urn:p> ?o BIND(BNODE("{label}") AS ?b) }}'
    built = graph.query(f"CONSTRUCT {{ ?b <urn:q> ?o }} WHERE {where}").graph
    graph.update(f"INSERT {{ ?b <urn:q> ?o }} WHERE {where}")
    assert (len(built), len(graph)) == (2, 4)
    for format in ("nt", "turtle", "xml", "json-ld"):
        for source in (built, graph):
            text = source.serialize(format=format)
            assert len(Graph().parse(data=text, format=format)) == len(source), format
