"""Triple terms and base directions in every format: written completely, or refused."""

import io
import json
import os
import subprocess
import sys
from types import SimpleNamespace

import pytest
import rdflib
import rdflib_turbo as rt
from rdflib.compare import isomorphic
from rdflib.plugins.serializers import hext
from rdflib.plugins.shared.jsonld.context import Context
from rdflib.serializer import Serializer
from rdflib.term import URIRef
from rdflib_turbo import _jsonld, _rdf12_output, _rdfxml

RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"
DIRECTION = '"x"@en--ltr'
TRIPLE = '<<( <urn:s> <urn:q> "a\\nb"@en--rtl )>>'
PLAIN = '<urn:a> <urn:p> "y"@en, "1"^^<http://www.w3.org/2001/XMLSchema#integer>, <urn:o> .\n'
LINES = ("nt", "nt11", "ntriples", "turtle", "longturtle", "n3")
QUADS = ("nquads", "trig")
XML = ("xml", "pretty-xml")
CLASSES = (rt.Graph, rt.Dataset)


def graph(cls, *terms):
    return cls().parse(
        data=PLAIN + "".join(f"<urn:a> <urn:p> {term} .\n" for term in terms), format="turtle"
    )


def objects(data):
    return {str(type(row[2]).__name__) + row[2].n3() for row in data.triples((None, None, None))}


def read(cls, text, format):
    return cls().parse(
        data=text, format={"pretty-xml": "xml", "longturtle": "turtle"}.get(format, format)
    )


def written():
    for cls in CLASSES:
        for format in LINES + XML + (QUADS if cls is rt.Dataset else ()):
            for term in (DIRECTION, TRIPLE):
                yield cls, format, term
        yield cls, "json-ld", DIRECTION


def refused():
    for cls in CLASSES:
        yield cls, "json-ld", TRIPLE
        # RDFLib writes TriX only for a dataset.
        for format in ("hext", "trix") if cls is rt.Dataset else ("hext",):
            for term in (DIRECTION, TRIPLE):
                yield cls, format, term


@pytest.mark.parametrize(("cls", "format", "term"), written())
def test_a_written_term_reads_back(cls, format, term, tmp_path):
    source = graph(cls, term)
    expected = objects(source)
    assert len(expected) == 4
    text = source.serialize(format=format)
    assert objects(read(cls, text, format)) == expected
    path = tmp_path / "out"
    source.serialize(path, format=format)
    stream = io.BytesIO()
    source.serialize(stream, format=format)
    encoded = source.serialize(format=format, encoding="utf-8")
    for document in (path.read_bytes(), stream.getvalue(), encoded):
        assert objects(read(cls, document, format)) == expected


@pytest.mark.parametrize(("cls", "format", "term"), refused())
def test_a_term_without_a_form_is_refused_before_writing(cls, format, term, tmp_path):
    source = graph(cls, term)
    path = tmp_path / "out"
    path.write_text("kept")
    stream = io.BytesIO()
    for destination in (None, path, str(path), stream):
        with pytest.raises(rt.UnrepresentableTermError, match="format='trig'") as caught:
            source.serialize(destination, format=format)
        assert term in str(caught.value)
    assert path.read_text() == "kept"
    assert stream.getvalue() == b""


@pytest.mark.parametrize("graph_name", ("", "<urn:g> "))
@pytest.mark.parametrize("term", (DIRECTION, TRIPLE, f"<<( _:b <urn:q> {TRIPLE} )>>"))
def test_a_patch_reads_back(term, graph_name):
    source = rt.Dataset().parse(data=f"<urn:a> <urn:p> {term} {graph_name}.", format="nquads")
    text = source.serialize(format="patch", operation="add")
    assert "--" in text
    again = rt.Dataset().parse(data=text, format="patch")
    assert set(again.quads()) == set(source.quads())
    removal = source.serialize(format="patch", operation="remove")
    assert len(again.parse(data=removal, format="patch")) == 0


@pytest.mark.parametrize("text", ('"x"@en--up', "<<( <urn:s> <urn:q> <urn:o>"))
def test_a_patch_with_a_wrong_term_is_refused(text):
    with pytest.raises(Exception, match=r"Failed to eat|Invalid line"):
        rt.Dataset().parse(data=f"A <urn:a> <urn:p> {text} .\n", format="patch")


LINKED = (
    "<urn:a> <urn:p> _:b . _:b <urn:q> 1 . <urn:c> <urn:r> <<( _:b <urn:q> 1 )>> .",
    "<urn:a> <urn:p> _:b . _:b <urn:q> 1 . "
    "<urn:c> <urn:r> <<( <urn:s> <urn:q> <<( <urn:s> <urn:q> _:b )>> )>> .",
    f"<urn:a> <urn:p> _:b . _:b <{RDF}first> <urn:i> ; <{RDF}rest> () . "
    "<urn:c> <urn:r> <<( <urn:s> <urn:q> _:b )>> .",
    "_:b <urn:q> 1 . <urn:c> <urn:r> <<( _:b <urn:q> 1 )>> .",
)


@pytest.mark.parametrize("cls", CLASSES)
@pytest.mark.parametrize("format", (*LINES, *XML))
@pytest.mark.parametrize("document", LINKED)
def test_a_blank_node_in_a_triple_term_stays_the_same_node(cls, format, document):
    source = cls().parse(data=document, format="turtle")
    again = read(cls, source.serialize(format=format), format)

    def linked(data):
        rows = list(data.triples((None, None, None)))
        term = next(row[2] for row in rows if type(row[2]) is rt.TripleTerm)
        return len(rows), sum(row[0] in set(term.named_nodes()) for row in rows)

    assert linked(again) == linked(source)
    assert linked(source)[1] > 0


@pytest.mark.parametrize("format", XML)
def test_xml_keeps_the_layout_and_the_prefixes(format):
    source = graph(rt.Graph, DIRECTION, "<<( <urn:s> <http://e.org/b/r> <urn:o> )>>")
    source.bind("its", "urn:")
    source.bind("e", "http://e.org/b/")
    source.add((URIRef("urn:a"), URIRef(RDF + "type"), rt.DirectionalLiteral("t", "en", "rtl")))
    text = source.serialize(format=format)
    assert 'its:p xml:lang="en" its1:dir="ltr">x</its:p>' in text
    assert '<e:r xmlns:e="http://e.org/b/" rdf:resource="urn:o"></e:r>' in text
    ordinary = [line for line in text.splitlines() if "dir=" not in line and "Triple" not in line]
    plain = graph(rt.Graph)
    plain.bind("its", "urn:")
    assert set(plain.serialize(format=format).splitlines()) <= set(ordinary)
    assert objects(read(rt.Graph, text, format)) == objects(source)


@pytest.mark.parametrize("encoding", ("utf-16", "utf-8-sig", "ascii"))
def test_pretty_xml_announces_the_version_in_every_encoding(encoding):
    source = graph(rt.Graph, DIRECTION)
    # RDFLib ends every document with a line feed of one byte.
    text = source.serialize(format="pretty-xml", encoding=encoding)[:-1].decode(encoding)
    text = text.replace(f'encoding="{encoding}"', 'encoding="utf-8"')
    assert objects(read(rt.Graph, text, "xml")) == objects(source)


def test_xml_refuses_the_predicate_of_a_triple_term_before_writing(tmp_path):
    source = rt.Graph().parse(data="<urn:a> <urn:p> <<( <urn:s> <urn:1> <urn:o> )>> .")
    path = tmp_path / "out"
    path.write_text("kept")
    for format in XML:
        with pytest.raises(ValueError, match=r"urn:1"):
            source.serialize(path, format=format)
    assert path.read_text() == "kept"


@pytest.mark.parametrize("format", (*XML, "hext", "trix", "json-ld"))
def test_a_term_added_during_the_writing_is_not_left_out(format, monkeypatch):
    # The check sees the graph as it was before another thread added the term.
    for module in (_rdf12_output, _rdfxml, _jsonld):
        monkeypatch.setattr(module, "first_terms", lambda graph, whole=True: (None, None))
    with pytest.raises((RuntimeError, rt.UnrepresentableTermError)):
        graph(rt.Dataset, TRIPLE).serialize(io.BytesIO(), format=format)


@pytest.mark.parametrize("cls", CLASSES)
@pytest.mark.parametrize("format", (*XML, "hext", "trix", "json-ld", "nt"))
def test_ordinary_data_has_the_text_of_rdflib(cls, format):
    import rdflib

    if format == "trix" and cls is rt.Graph:
        pytest.skip("RDFLib writes TriX only for a dataset")
    original = (rdflib.Graph if cls is rt.Graph else rdflib.Dataset)().parse(
        data=PLAIN, format="turtle"
    )
    ours, theirs = (item.serialize(format=format) for item in (graph(cls), original))
    assert sorted(ours.splitlines()) == sorted(theirs.splitlines())


@pytest.mark.parametrize("format", ("hext", "trix"))
def test_a_named_graph_is_checked_too(format):
    data = rt.Dataset().parse(data=f"<urn:g> {{<urn:a> <urn:p> {DIRECTION}}}", format="trig")
    with pytest.raises(rt.UnrepresentableTermError):
        data.serialize(format=format)


@pytest.mark.parametrize("union", (False, True))
@pytest.mark.parametrize("term", (DIRECTION, TRIPLE))
@pytest.mark.parametrize("format", (*LINES, *QUADS, *XML, "json-ld", "hext", "trix", "patch"))
def test_a_term_of_a_named_graph_is_written_where_other_values_are(format, term, union):
    text = f'<urn:a> <urn:p> "mark" . <urn:g> {{ <urn:b> <urn:p> "named", {term} }}'
    data = rt.Dataset(default_union=union).parse(data=text, format="trig")
    options = {"operation": "add"} if format == "patch" else {}
    plain = rdflib.Dataset(default_union=union)
    plain.parse(data=text.replace(term, '"other"'), format="trig")
    has_named_graphs = "other" in plain.serialize(format=format, **options)
    if has_named_graphs and (format in ("hext", "trix") or (format, term) == ("json-ld", TRIPLE)):
        with pytest.raises(rt.UnrepresentableTermError):
            data.serialize(format=format)
        return
    written = data.serialize(format=format, **options)
    assert ("named" in written) == has_named_graphs
    kinds = {type(o) for *_, o, _ in read(rt.Dataset, written, format).quads()}
    assert bool(kinds & {rt.DirectionalLiteral, rt.TripleTerm}) == has_named_graphs


def test_only_the_written_graph_is_checked():
    data = rt.Dataset().parse(
        data=f"<urn:a> <urn:p> 1 . <urn:g> {{<urn:a> <urn:p> {TRIPLE}}}", format="trig"
    )
    assert data.default_graph.serialize(format="hext")
    with pytest.raises(rt.UnrepresentableTermError):
        data.graph("urn:g").serialize(format="hext")


def test_a_graph_with_formulas_is_checked(tmp_path):
    source = rt.Graph().parse(
        data=f"<urn:a> <urn:p> {DIRECTION}, {TRIPLE} . {{<urn:a> <urn:b> 1}} <urn:q> <urn:c> .",
        format="n3",
    )
    with pytest.raises(rt.UnrepresentableTermError):
        source.serialize(tmp_path / "out", format="hext")
    # RDFLib leaves out the statements of formulas in RDF/XML.
    again = read(rt.Graph, source.serialize(format="xml"), "xml")
    assert objects(again) == objects(
        rt.Graph().parse(data=f"<urn:a> <urn:p> {DIRECTION}, {TRIPLE} .")
    )
    data = rt.Dataset()
    data.parse(
        data=f"<urn:a> <urn:p> {TRIPLE} . {{<urn:a> <urn:b> 1}} <urn:q> <urn:c> .", format="n3"
    )
    with pytest.raises(rt.UnrepresentableTermError):
        data.serialize(tmp_path / "out", format="trix")
    assert not (tmp_path / "out").exists()


@pytest.mark.parametrize(
    "term",
    (
        {"@language": "en"},
        {"@type": "@id"},
        {"@type": "@vocab"},
        {"@container": "@language"},
        {"@container": "@set"},
        {"@container": "@list"},
    ),
)
def test_json_ld_keeps_the_direction_with_a_context(term):
    context = {"p": {"@id": "urn:p", **term}, "type": "@type"}
    source = rt.Graph().parse(data=f"<urn:a> <urn:p> {DIRECTION}, ({DIRECTION}) ; a {DIRECTION} .")
    text = source.serialize(format="json-ld", context=context)
    assert isomorphic(read(rt.Graph, text, "json-ld"), source)
    source.parse(data=f"<urn:a> <urn:p> ({TRIPLE}) .")
    with pytest.raises(rt.UnrepresentableTermError):
        source.serialize(format="json-ld", context=context)


IN_LANGUAGE = ('"y"@en', '"y"@nl', '"y"', '"1"^^<urn:t>', "1", DIRECTION, '"y"@en--rtl', "<urn:o>")
DIRECTED_CONTEXTS = (
    {"@language": "en", "@direction": "ltr"},
    {"@direction": "ltr", "p": {"@id": "urn:p", "@language": "en"}},
    {"p": {"@id": "urn:p", "@language": "en", "@direction": "rtl"}},
    {"p": {"@id": "urn:p", "@container": "@language", "@direction": "rtl"}},
    {"@direction": "rtl", "p": {"@id": "urn:p", "@container": ["@language", "@set"]}},
    {"@language": "en", "p": {"@id": "urn:p", "@direction": "rtl"}},
    {"@language": "en", "p": {"@id": "urn:p", "@direction": "rtl", "@container": "@set"}},
    {"@language": "en", "p": {"@id": "urn:p", "@direction": "rtl", "@container": "@list"}},
    {"@language": "en", "@direction": "ltr", "@vocab": "urn:"},
    {"@language": "en", "@vocab": "urn:", "p": {"@direction": "rtl", "@type": "@id"}},
    [{"@direction": "rtl"}, {"@direction": None, "@language": "en"}],
    [{"@direction": "rtl"}, None],
    {"T": {"@id": "urn:T", "@context": [{"@direction": "rtl"}]}, "@language": "en"},
)


@pytest.mark.parametrize("cls", CLASSES)
@pytest.mark.parametrize("context", DIRECTED_CONTEXTS)
@pytest.mark.parametrize("terms", (*((term,) for term in IN_LANGUAGE), IN_LANGUAGE))
def test_json_ld_gives_no_term_the_direction_of_the_context(cls, context, terms):
    values = " ".join(terms)
    source = cls().parse(
        data=f"<urn:a> a <urn:T> ; <urn:p> {', '.join(terms)}, ({values}) ; <urn:q> ({values}), "
        f"([<urn:p> {', '.join(terms)}] {values}) .",
        format="turtle",
    )
    text = source.serialize(format="json-ld", context=context)
    again = read(cls, text, "json-ld")
    if cls is rt.Dataset:
        source, again = source.default_graph, again.default_graph
    assert isomorphic(again, source), text


@pytest.mark.parametrize(
    ("context", "member"),
    (
        ({"p": {"@id": "urn:p", "@language": "en", "@direction": None}}, {"p": "y"}),
        (
            {"p": {"@id": "urn:p", "@container": "@language", "@direction": None}},
            {"p": {"en": "y"}},
        ),
        ({"q": {"@id": "urn:q", "@direction": "ltr"}, "@language": "en"}, {"urn:p": "y"}),
    ),
)
def test_json_ld_keeps_the_short_form_where_it_has_no_direction(context, member):
    if "q" not in context:
        context = {"@direction": "rtl", **context}
    source = rt.Graph().parse(data='<urn:a> <urn:p> "y"@en .')
    document = json.loads(source.serialize(format="json-ld", context=context))
    assert member.items() <= document.items()
    assert isomorphic(read(rt.Graph, json.dumps(document), "json-ld"), source)


def test_json_ld_leaves_a_protected_direction():
    context = [
        {"@protected": True, "p": {"@id": "urn:p", "@language": "en"}},
        {"p": {"@id": "urn:p", "@language": "en"}},
    ]
    source = rt.Graph().parse(data='<urn:a> <urn:p> "y"@en .')
    assert json.loads(source.serialize(format="json-ld", context=context))["p"] == "y"


def test_json_ld_takes_a_finished_context_of_rdflib():
    context = Context({"@language": "en", "@direction": "ltr", "p": "urn:p"})
    source = rt.Graph().parse(data='<urn:a> <urn:p> "y"@en .')
    text = source.serialize(format="json-ld", context=context)
    assert json.loads(text)["p"] == "y"
    assert isomorphic(read(rt.Graph, text, "json-ld"), source)


@pytest.mark.parametrize("cls", CLASSES)
def test_the_first_rdf12_terms_are_found(cls):
    data = graph(cls)
    assert data.first_rdf12_terms() == (None, None)
    data.parse(data=f"<urn:a> <urn:p> {DIRECTION} .", format="turtle")
    assert data.first_rdf12_terms() == (DIRECTION, None)
    data.parse(data=f"<urn:a> <urn:p> {TRIPLE} .", format="turtle")
    assert data.first_rdf12_terms() == (DIRECTION, TRIPLE)
    data.remove((None, None, None))
    assert data.first_rdf12_terms() == (None, None)


def test_each_graph_is_searched_for_itself_and_a_dataset_as_a_whole():
    data = rt.Dataset().parse(data=f"<urn:g> {{<urn:a> <urn:p> {TRIPLE}}}", format="trig")
    assert data.first_rdf12_terms() == (None, TRIPLE)
    assert data.default_graph.first_rdf12_terms() == (None, None)
    assert data.graph("urn:g").first_rdf12_terms() == (None, TRIPLE)
    with data.transaction() as transaction:
        transaction.remove((None, None, None))
        assert transaction.first_rdf12_terms() == (None, None)
    assert data.first_rdf12_terms() == (None, None)


@pytest.mark.parametrize("format", XML)
def test_our_xml_writers_take_a_graph_of_rdflib(format):
    permitted = _rdfxml.PERMITTED[rdflib.plugin.get(format, Serializer)]
    source = rdflib.Graph().parse(data=PLAIN, format="turtle")
    assert source.serialize(format=permitted) == source.serialize(format=format)
    source.add((URIRef("urn:a"), URIRef("urn:p"), rt.DirectionalLiteral("x", "en", "ltr")))
    assert 'its:dir="ltr"' in source.serialize(format=permitted)


def test_hextuples_leave_out_formulas_as_rdflib_does():
    source = rt.Graph().parse(
        data="{<urn:a> <urn:b> 1} <urn:q> <urn:c> . <urn:c> <urn:q> {<urn:a> <urn:b> 2}, 3 .",
        format="n3",
    )
    text = source.serialize(format="hext")
    assert text == source.serialize(format="rdflib-turbo:RefusingHextuplesSerializer")
    assert [json.loads(line)[2] for line in text.splitlines()] == ["3"]


@pytest.mark.parametrize("has_orjson", (False, True))
def test_hextuples_are_those_of_rdflib(has_orjson, monkeypatch):
    # RDFLib uses orjson if it's installed. It writes bytes, with the new line.
    orjson = SimpleNamespace(
        OPT_APPEND_NEWLINE=1,
        Fragment=json.loads,
        dumps=lambda line, option: json.dumps(line).encode() + b"\n",
    )
    monkeypatch.setattr(hext, "orjson", orjson, raising=False)
    monkeypatch.setattr(hext, "_HAS_ORJSON", has_orjson)
    text = '_:a <urn:p> _:b, <urn:o>, "x", "y"@en, 1 .'
    source = rt.Graph().parse(data=text, format="turtle")
    reference = rdflib.Graph()
    for triple in source:
        reference.add(triple)
    written = source.serialize(format="hext").splitlines()
    assert len(written) == 5
    assert sorted(written) == sorted(reference.serialize(format="hext").splitlines())


@pytest.mark.parametrize("term", (DIRECTION, TRIPLE))
def test_pretty_xml_writes_a_type_that_is_no_name_to_a_file(term, tmp_path):
    source = rt.Graph().parse(data=f"<urn:a> a {term}, <urn:T> .")
    source.serialize(tmp_path / "out", format="pretty-xml")
    assert isomorphic(rt.Graph().parse(tmp_path / "out", format="xml"), source)


@pytest.mark.parametrize("format", XML)
@pytest.mark.parametrize("terms", ((), (DIRECTION,), (TRIPLE,)))
def test_xml_to_a_file_looks_for_the_terms_once(format, terms, monkeypatch, tmp_path):
    source = graph(rt.Graph, *terms)
    text = source.serialize(format=format)
    calls = []

    def counted(*arguments, **options):
        calls.append(arguments)
        return _rdf12_output.first_terms(*arguments, **options)

    monkeypatch.setattr(_rdfxml, "first_terms", counted)
    source.serialize(tmp_path / "out", format=format)
    assert len(calls) == 1
    assert (tmp_path / "out").read_text() == text


def test_print_shows_both_terms(capsys):
    graph(rt.Graph, DIRECTION, TRIPLE).print()
    shown = capsys.readouterr().out
    assert '"x"@en--ltr' in shown
    assert "<<( <urn:s> <urn:q>" in shown


def test_store_writes_both_terms():
    store = rt.Store()
    store.parse(data=f"<urn:a> <urn:p> {DIRECTION}, {TRIPLE} .")
    for format in ("nquads", "nt", "turtle", "trig", "n3", "xml"):
        again = rt.Store()
        again.parse(data=store.serialize(format=format), format=format)
        assert set(again.serialize().splitlines()) == set(store.serialize().splitlines())
    with pytest.raises(ValueError, match=r"RDF 1\.2"):
        store.serialize(format="json-ld")


def test_the_start_up_alias_writes_and_refuses_the_same():
    code = f"""
import rdflib
assert rdflib.Graph.__module__.startswith('rdflib_turbo')
for cls in (rdflib.Graph, rdflib.Dataset):
    g = cls().parse(data='<urn:a> <urn:p> {DIRECTION} .', format='turtle')
    for format in ('nt', 'xml', 'pretty-xml', 'json-ld'):
        text = g.serialize(format=format)
        again = cls().parse(data=text, format=format.replace('pretty-', ''))
        assert '--ltr' in again.serialize(format='nt'), text
    try:
        g.serialize(format='hext')
    except NotImplementedError as error:
        print(type(error).__name__)
"""
    environment = os.environ | {"RDFLIB_TURBO_ALIAS": "1", "TURBO_ALIAS": "1"}
    start = "import rdflib_turbo_alias\nrdflib_turbo_alias.install()\n"
    done = subprocess.run(
        [sys.executable, "-c", start + code], env=environment, capture_output=True, text=True
    )
    assert done.returncode == 0, done.stderr
    assert done.stdout.split() == ["UnrepresentableTermError"] * 2
