"""Query results with RDF 1.2 terms, written and read in the formats of SPARQL 1.2."""

import io
import json
import os
import subprocess
import sys

import pytest
import rdflib
import rdflib_turbo as rt
from rdflib import plugin
from rdflib.plugins.sparql.results.jsonresults import JSONResult, JSONResultSerializer
from rdflib.plugins.sparql.results.xmlresults import XMLResult, XMLResultSerializer
from rdflib.query import Result, ResultException
from rdflib_turbo import DirectionalLiteral, TripleTerm
from rdflib_turbo._formula_sparql import evaluate_prepared

FORMATS = ("json", "xml", "application/sparql-results+json", "application/sparql-results+xml")
TERMS = (
    '"a<&\\"b\\n"@ar--rtl',
    '""@en-GB--ltr',
    "<<( <urn:s> <urn:q> _:b )>>",
    '<<( _:b <urn:q> <<( <urn:s> <urn:q> "x"@en--ltr )>> )>>',
    '<<( <urn:s> <urn:q> "x"@nl )>>',
    "<<( <urn:s> <urn:q> 0 )>>",
    '<<( <urn:s> <urn:q> "x" )>>',
)
PLAIN = """
<urn:a> <urn:p> "x", "<&\\"é"@en, 1, "x"^^<urn:t>, <urn:o?a&b>, _:b, "", true .
<urn:b> <urn:p> "y" .
"""
SELECT = "SELECT ?s ?o ?none { ?s ?p ?o } ORDER BY ?s ?o"


def rows(result):
    return [dict(row) for row in result.bindings]


def original(result, serializer):
    stream = io.BytesIO()
    serializer(result).serialize(stream, encoding="utf-8")
    return stream.getvalue()


@pytest.mark.parametrize("format", FORMATS)
@pytest.mark.parametrize("term", TERMS)
@pytest.mark.parametrize("source", (rt.Graph, rt.Dataset, rt.Store))
def test_a_written_term_reads_back(source, term, format, tmp_path):
    data = source()
    data.parse(data=f"<urn:a> <urn:p> {term}, 2 .", format="turtle")
    result = data.query(SELECT)
    text = result.serialize(format=format)
    assert rows(rt.Result.parse(io.BytesIO(text), format=format)) == rows(result)
    assert rows(
        rt.Result.parse(io.BytesIO(text), content_type="xml" if b"<?xml" in text else "json")
    )
    result.serialize(str(tmp_path / "out"), format=format)
    assert (tmp_path / "out").read_bytes() == text


def test_the_text_is_that_of_the_standard():
    data = rt.Graph().parse(data='<urn:a> <urn:p> "x"@ar--rtl .')
    result = data.query("SELECT ?o { ?s ?p ?o }")
    assert json.loads(result.serialize(format="json"))["results"]["bindings"] == [
        {"o": {"type": "literal", "value": "x", "xml:lang": "ar", "its:dir": "rtl"}}
    ]
    literal = (
        '<binding name="o"><literal xmlns:its="http://www.w3.org/2005/11/its" xml:lang="ar" '
        'its:version="2.0" its:dir="rtl">x</literal></binding>'
    )
    assert literal in result.serialize(format="xml").decode()
    data = rt.Graph().parse(data='<urn:a> <urn:p> <<( <urn:s> <urn:q> "x"@en )>> .')
    result = data.query("SELECT ?o { ?s ?p ?o }")
    assert json.loads(result.serialize(format="json"))["results"]["bindings"] == [
        {
            "o": {
                "type": "triple",
                "value": {
                    "subject": {"type": "uri", "value": "urn:s"},
                    "predicate": {"type": "uri", "value": "urn:q"},
                    "object": {"type": "literal", "value": "x", "xml:lang": "en"},
                },
            }
        }
    ]
    assert (
        "<triple><subject><uri>urn:s</uri></subject><predicate><uri>urn:q</uri></predicate>"
        '<object><literal xml:lang="en">x</literal></object></triple>'
    ) in result.serialize(format="xml").decode()


@pytest.mark.parametrize("query", (SELECT, "ASK {}", "SELECT ?x {} ", "SELECT ?s { ?s ?s ?s }"))
@pytest.mark.parametrize(
    ("format", "serializer"), (("json", JSONResultSerializer), ("xml", XMLResultSerializer))
)
def test_ordinary_results_have_the_text_of_rdflib(query, format, serializer):
    result = rt.Graph().parse(data=PLAIN).query(query)
    text = result.serialize(format=format)
    assert text == original(result, serializer)
    again = rt.Result.parse(io.BytesIO(text), format=format)
    assert isinstance(again, JSONResult if format == "json" else XMLResult)
    if result.type == "ASK":
        assert again.askAnswer is True
    else:
        assert again.vars == result.vars
        assert rows(again) == rows(result)


def test_an_unbound_variable_of_rdflib_is_left_out():
    result = rt.Result("SELECT")
    result.vars = [rdflib.Variable("a"), rdflib.Variable("b")]
    result.bindings = [{result.vars[0]: None, result.vars[1]: rdflib.Literal("x")}]
    assert result.serialize(format="json") == original(result, JSONResultSerializer)


def document(format, attributes):
    if format == "json":
        value = json.dumps({"type": "literal", "value": "x", **attributes})
        return f'{{"head": {{"vars": ["o"]}}, "results": {{"bindings": [{{"o": {value}}}]}}}}'
    names = "".join(f' {name}="{value}"' for name, value in attributes.items())
    return (
        '<sparql xmlns="http://www.w3.org/2005/sparql-results#" its:version="2.0" '
        'xmlns:its="http://www.w3.org/2005/11/its"><head><variable name="o"/></head><results>'
        f'<result><binding name="o"><literal{names}>x</literal></binding></result></results></sparql>'
    )


@pytest.mark.parametrize("format", ("json", "xml"))
def test_a_direction_is_read_as_in_the_other_formats(format, caplog):
    def read(**attributes):
        attributes = {name.replace("_", ":"): value for name, value in attributes.items()}
        text = document(format, attributes)
        return rows(rt.Result.parse(io.BytesIO(text.encode()), format=format))[0].popitem()[1]

    assert read(xml_lang="ar", its_dir="rtl") == DirectionalLiteral("x", "ar", "rtl")
    assert not caplog.records
    assert read(its_dir="rtl") == rdflib.Literal("x")
    assert "has no language" in caplog.text
    assert read(its_dir="rtl", datatype="urn:t") == rdflib.Literal(
        "x", datatype=rdflib.URIRef("urn:t")
    )
    with pytest.raises(ValueError, match="up"):
        read(xml_lang="ar", its_dir="up")


LANG, DIR_LANG = f"{rdflib.RDF}langString", f"{rdflib.RDF}dirLangString"


@pytest.mark.parametrize("format", ("json", "xml"))
def test_a_language_with_its_own_datatype_is_kept(format, caplog):
    def read(datatype, **attributes):
        text = document(format, {"xml:lang": "ar", "datatype": datatype, **attributes})
        return rows(rt.Result.parse(io.BytesIO(text.encode()), format=format))[0].popitem()[1]

    rtl = {"its:dir": "rtl"}
    assert read(DIR_LANG, **rtl) == DirectionalLiteral("x", "ar", "rtl")
    assert read(LANG) == rdflib.Literal("x", lang="ar")
    for datatype in (LANG, "urn:t"):
        with pytest.raises(TypeError):
            read(datatype, **rtl)
    for datatype in (DIR_LANG, "urn:t"):
        if format == "json":
            with pytest.raises(TypeError):
                read(datatype)
        else:
            # RDFLib's XML reader takes the datatype.
            assert read(datatype) == rdflib.Literal("x", datatype=rdflib.URIRef(datatype))
    assert not caplog.records


@pytest.mark.parametrize("format", ("json", "xml"))
def test_zero_false_and_carriage_returns_are_written(format):
    query = r"""SELECT * { VALUES ?x {
        0 0.0 "0.0"^^<http://www.w3.org/2001/XMLSchema#double> false ""
        "P0D"^^<http://www.w3.org/2001/XMLSchema#duration> "0"^^<urn:t> "a\r\nb\r" "\r"@en "\r&<"^^<urn:t> "&#13;" 1 } }"""
    result = rt.Graph().query(query)
    text = result.serialize(format=format)
    assert len(result) == 12
    assert rows(rt.Result.parse(io.BytesIO(text), format=format)) == rows(result)
    assert rows(Result.parse(io.BytesIO(text), format=format)) == rows(result)


def test_only_those_texts_differ_from_rdflib_in_xml():
    result = rt.Graph().query(r'SELECT * { VALUES ?x { 0 false "a\rb" "c\nd" 1 } }')
    text = result.serialize(format="xml")
    integer, boolean = (
        f'<literal datatype="{rdflib.XSD}{n}">'.encode() for n in ("integer", "boolean")
    )
    changes = (
        (integer + b"0<", integer + b"<"),
        (boolean + b"false<", boolean + b"<"),
        (b"a&#13;b", b"a\rb"),
    )
    for ours, theirs in changes:
        assert text.count(ours) == 1
        text = text.replace(ours, theirs)
    assert text == original(result, XMLResultSerializer)


@pytest.mark.parametrize("language", ({}, {"xml:lang": "ar"}))
def test_a_null_direction_is_none(language, caplog):
    text = document("json", {**language, "its:dir": None})
    [row] = rows(rt.Result.parse(io.BytesIO(text.encode()), format="json"))
    assert list(row.values()) == [rdflib.Literal("x", lang=language.get("xml:lang"))]
    assert not caplog.records


@pytest.mark.parametrize("format", ("json", "xml", "csv", "tsv"))
def test_every_format_is_read_as_our_result(format):
    text = "?x\n1\n" if format == "tsv" else rt.Graph().query("SELECT (1 AS ?x) {}")
    text = text.encode() if format == "tsv" else text.serialize(format=format)
    read = rt.Result.parse(io.BytesIO(text), format=format)
    assert isinstance(read, rt.Result)
    assert [str(term) for row in read for term in row] == ["1"]
    assert rows(read) == rows(Result.parse(io.BytesIO(text), format=format))


def test_xml_with_comments_in_a_triple_term_is_read():
    part = "<!-- c --><uri>urn:a</uri>"
    text = document("xml", {}).replace(
        "<literal>x</literal>",
        f"<triple><!-- c --><subject>{part}</subject><predicate>{part}</predicate>"
        f"<object>{part}</object></triple>",
    )
    [row] = rows(rt.Result.parse(io.BytesIO(text.encode()), format="xml"))
    name = rdflib.URIRef("urn:a")
    assert list(row.values()) == [TripleTerm(name, name, name)]


def test_unknown_terms_are_still_refused():
    text = document("json", {}).replace('"literal"', '"other"')
    with pytest.raises(NotImplementedError):
        rt.Result.parse(io.BytesIO(text.encode()), format="json")
    result = rt.Result("SELECT")
    result.vars = [rdflib.Variable("a")]
    result.bindings = [{result.vars[0]: object()}]
    with pytest.raises(ResultException):
        result.serialize(format="json")


OWN = """
from rdflib import plugin
from rdflib.query import ResultSerializer
plugin.register("json", ResultSerializer, "rdflib.plugins.sparql.results.txtresults",
                "TXTResultSerializer")
"""


@pytest.mark.parametrize("order", ("before", "after"))
def test_your_own_result_format_stays(order):
    ours = """
import rdflib_turbo as rt
result = rt.Graph().query("SELECT ?x {}")
"""
    code = OWN + ours if order == "before" else ours + OWN
    code += (
        "assert result.serialize(format='json').startswith(b'x'), result.serialize(format='json')"
    )
    subprocess.run([sys.executable, "-P", "-c", code], check=True)


UNCHANGED = """
import io, sys
import rdflib
from rdflib import plugin
from rdflib.query import Result, ResultParser, ResultSerializer
if sys.argv[1] == "turbo":
    import rdflib_turbo as rt
    rt.Graph().query("SELECT ?x {}").serialize(format="json")
    rt.Result.parse(io.BytesIO(rt.Graph().query("ASK {}").serialize()))
data = rdflib.graph.Graph()
data.parse(data='<urn:a> <urn:p> "\u00e9"@en, 1 . <urn:b> <urn:p> _:b, "" .', format="turtle")
for key in ("json", "xml", "application/sparql-results+json", "application/sparql-results+xml"):
    for kind in (ResultParser, ResultSerializer):
        print(key, plugin.get(key, kind))
for query in ("SELECT ?s ?p { ?s ?p ?o } ORDER BY ?s", "SELECT ?o { <urn:a> ?p ?o } ORDER BY ?o", "ASK {}"):
    result = data.query(query)
    print(type(result))
    for format in ("json", "xml"):
        for encoding in ("utf-8", "latin-1"):
            try:
                text = result.serialize(format=format, encoding=encoding)
                print(text, Result.parse(io.BytesIO(text), format=format).bindings)
            except Exception as error:
                print(type(error), error)
text = data.query("CONSTRUCT { ?s ?p 1 } { ?s ?p ?o }").serialize(format="nt", encoding="ascii")
print(sorted(text.splitlines()))
"""


@pytest.mark.parametrize("alias", ("0", "1"))
def test_rdflib_itself_stays_the_same(alias):
    texts = [
        subprocess.run(
            [sys.executable, "-P", "-c", UNCHANGED, which],
            check=True,
            capture_output=True,
            text=True,
            env={**os.environ, "RDFLIB_TURBO_ALIAS": alias if which == "turbo" else "0"},
        ).stdout
        for which in ("turbo", "rdflib")
    ]
    assert texts[0] == texts[1]
    assert "Rdf12" not in texts[0]


class Destination(io.BytesIO):
    def close(self):
        """Keep the bytes."""


@pytest.mark.parametrize("query", (SELECT, "ASK {}", "CONSTRUCT WHERE { ?s ?p ?o }"))
@pytest.mark.parametrize("encoding", ("utf-8", "latin-1", "utf-16", "no-encoding"))
@pytest.mark.parametrize("format", ("json", "xml", "csv", "txt", "nt", "nonsense"))
def test_destinations_encodings_and_errors_are_those_of_rdflib(format, encoding, query, tmp_path):
    ours = rt.Graph().parse(data='<urn:a> <urn:p> "\u00e9"@en .').query(query)
    theirs = Result(ours.type)
    theirs.vars, theirs.bindings, theirs.askAnswer = ours.vars, ours.bindings, ours.askAnswer
    theirs.graph = ours.graph

    def written(result):
        found = []
        for destination in (
            None,
            Destination(),
            str(tmp_path / "out"),
            (tmp_path / "out").as_uri(),
        ):
            try:
                text = result.serialize(destination, encoding=encoding, format=format)
            except Exception as error:
                found.append((type(error), str(error)))
                continue
            if isinstance(destination, Destination):
                text = destination.getvalue()
            elif destination:
                text = (tmp_path / "out").read_bytes()
            found.append(text)
        return found

    assert written(ours) == written(theirs)


def test_a_result_that_was_read_is_written_in_full():
    data = rt.Graph().parse(data='<urn:a> <urn:p> "x"@ar--rtl .')
    result = data.query("SELECT ?o { ?s ?p ?o }")
    assert type(result) is rt.Result
    for first, second in (("json", "xml"), ("xml", "json")):
        read = result.parse(io.BytesIO(result.serialize(format=first)), format=first)
        assert read.serialize(format=second) == result.serialize(format=second)


def test_the_default_format_is_xml_and_an_unknown_one_an_error():
    text = rt.Graph().query("ASK {}").serialize()
    assert rt.Result.parse(io.BytesIO(text)).askAnswer is True
    with pytest.raises(plugin.PluginException):
        rt.Result.parse(io.BytesIO(text), format="nonsense")


def test_a_prepared_query_evaluated_by_rdflib_has_the_same_formats():
    data = rt.Graph().parse(data='<urn:a> <urn:p> "x"@ar--rtl .')
    result = evaluate_prepared(data, "SELECT ?o { ?s ?p ?o }", {})
    assert b'its:dir="rtl"' in result.serialize(format="xml")


# What Python's `splitlines` takes for the end of a line, and CSV and TSV don't.
NO_LINE_BREAKS = "\v\f\x1c\x1d\x1e\x85\u2028\u2029"


class OnlyRead:
    """The least that RDFLib asks of a source."""

    def __init__(self, data):
        self.read = io.BytesIO(data).read


@pytest.mark.parametrize("source", (io.BytesIO, OnlyRead, lambda data: io.StringIO(data.decode())))
@pytest.mark.parametrize(
    ("format", "end"),
    [
        ("csv", "\n"),
        ("csv", "\r\n"),
        ("text/csv", "\n"),
        # TSV has no other line break, and RDFLib refuses one.
        ("tsv", "\n"),
        ("text/tab-separated-values", "\n"),
    ],
)
def test_only_a_line_break_ends_a_row(format, end, source):
    values = [f"a{character}b" for character in NO_LINE_BREAKS] + ["é", NO_LINE_BREAKS]
    if "csv" in format:
        text = end.join(["x,y", *(f'{value},"{value}"' for value in values), ""])
    else:
        text = end.join(["?x\t?y", *(f'"{value}"\t"{value}"' for value in values), ""])
    result = rt.Result.parse(source(text.encode()), format=format)
    assert [[str(term) for term in row] for row in result] == [[value] * 2 for value in values]


def test_csv_keeps_line_breaks_inside_quotes_and_leaves_the_source_open():
    values = ["a\nb", "a\rb", "a\r\nb", 'a"b,c', "\u2028\n\u2028"]
    result = rt.Graph().query("SELECT * { VALUES ?x { 1 } }")
    name = result.vars[0]
    result.bindings = [{name: rdflib.Literal(value)} for value in values]
    source = io.BytesIO(result.serialize(format="csv"))
    assert [str(row[0]) for row in rt.Result.parse(source, format="csv")] == values
    assert not source.closed
    with pytest.raises(UnicodeDecodeError):
        rt.Result.parse(io.BytesIO(b"x\n\xff\n"), format="csv")


def test_rdflib_still_reads_csv_as_before():
    text = "x\na\u2028b\n".encode()
    assert len(Result.parse(io.BytesIO(text), format="csv").bindings) == 2
    assert len(rt.Result.parse(io.BytesIO(text), format="csv").bindings) == 1
