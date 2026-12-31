"""What JSON-LD and RDF/XML documents have that is ignored is said so in the log."""

import logging

import pytest
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Graph, Store

BAD = {
    "relative": '"x"',
    "relative @id": '{"@id":"a/b"}',
    "invalid": '"http://e.org/a b"',
    "invalid @id": '{"@id":"http://e.org/{x}"}',
    "no IRI": '{"@type":"@id"}',
}
KEPT = (URIRef("urn:s"), URIRef("urn:p"), Literal("v"))


def document(term, use='"t":"dropped",'):
    return f'{{"@context":{{"t":{term},"p":"urn:p"}},"@id":"urn:s",{use}"p":"v"}}'


@pytest.mark.parametrize("kind", (Graph, Dataset))
@pytest.mark.parametrize("use", ('"t":"dropped",', ""), ids=("used", "not used"))
@pytest.mark.parametrize("term", BAD)
def test_the_rest_of_the_document_is_read(kind, term, use, caplog):
    graph = kind().parse(data=document(BAD[term], use), format="json-ld")
    assert [quad[:3] for quad in graph.triples((None, None, None))] == [KEPT]
    (record,) = caplog.records
    assert record.name == "rdflib_turbo"
    assert record.levelno == logging.WARNING
    assert 'JSON-LD term "t" at line 1, byte ' in record.getMessage()


@pytest.mark.parametrize(
    ("term", "kept"),
    [
        # The term cannot be a prefix, so t:x is an IRI. RDFLib reads the same.
        ('"x"', 1),
        ('"http://e.org/a b"', 1),
        # RDFLib reads an IRI with a space or a brace. 0.2.32 left the statement out, too.
        ('"http://e.org/a b#"', 0),
        ('"http://e.org/{x}/"', 0),
    ],
)
def test_a_name_that_starts_with_an_ignored_term(term, kept, caplog):
    graph = Graph().parse(data=document(term, '"t:x":"y",'), format="json-ld")
    assert len(list(graph.triples((None, URIRef("t:x"), None)))) == kept
    assert len(graph) == 1 + kept
    assert caplog.records


@pytest.mark.parametrize(
    "use",
    [
        '"urn:l":{"@list":["a",{"@id":"t:x"}]},',
        '"urn:l":{"@value":"v","@type":"t"},',
    ],
)
def test_a_list_or_literal_that_would_change_is_refused(use):
    graph = Graph()
    with pytest.raises(ValueError, match="JSON-LD processing failed"):
        graph.parse(data=document('"http://e.org/a b#"', use), format="json-ld")
    assert len(graph) == 0


def test_a_store_warns_as_well(caplog):
    with Store() as store:
        store.parse(data=document(BAD["relative"]), format="json-ld")
        with store.transaction() as transaction:
            transaction.parse(data=document(BAD["relative"]), format="json-ld")
    assert len(caplog.records) == 2


def test_only_a_few_terms_are_named(caplog):
    terms = ",".join(f'"t{n}":"x{n}"' for n in range(1_000))
    Graph().parse(data=f'{{"@context":{{{terms}}},"@id":"urn:s","urn:p":1}}', format="json-ld")
    messages = [record.getMessage() for record in caplog.records]
    assert len(messages) == 6
    assert messages[-1] == "995 more JSON-LD terms are ignored"


RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"


@pytest.mark.parametrize("name", ["langString", "dirLangString"])
@pytest.mark.parametrize("use", ["{}", '{{"@list": [1, {}]}}'])
@pytest.mark.parametrize("make", [Graph, Dataset, Store])
def test_a_value_that_needs_a_language_is_refused(make, use, name):
    value = use.format(f'{{"@value": "x", "@type": "{RDF}{name}"}}')
    data = make()
    with pytest.raises(
        ValueError,
        match=rf"line 1, byte \d+: the value \"x\" has the datatype .*{name}.* needs a language tag",
    ):
        data.parse(data=f'{{"@id": "urn:s", "urn:p": {value}, "urn:q": 1}}', format="json-ld")
    assert len(data) == 0


def test_repeated_members_are_logged(caplog):
    graph = Graph().parse(
        data='{"@id": "urn:s", "urn:p": "x", "urn:p": "y", "urn:q": 1}', format="json-ld"
    )
    assert {str(term) for term in graph.objects()} == {"y", "1"}
    (record,) = caplog.records
    assert record.getMessage().startswith('JSON-LD member "urn:p"')
    assert record.getMessage().endswith("its object has it again, and the last counts")


@pytest.mark.parametrize("direction", ["", ', "@direction": "ltr"'])
def test_a_value_with_a_wrong_language_tag_is_logged(caplog, direction):
    value = f'{{"@value": "x", "@language": "a b"{direction}}}'
    graph = Graph().parse(
        data=f'{{"@id": "urn:s", "urn:p": {value}, "urn:q": 1}}', format="json-ld"
    )
    assert [str(term) for term in graph.objects()] == ["1"]
    (record,) = caplog.records
    assert record.getMessage().startswith('JSON-LD language "a b"')
    assert record.getMessage().endswith("it is no language tag, and its value is left out")


def test_nothing_is_logged_for_a_document_that_is_refused(caplog):
    with pytest.raises(ValueError, match="byte"):
        Graph().parse(data=document(BAD["relative"])[:-1], format="json-ld")
    assert not caplog.records


def test_a_value_that_needs_a_language_is_refused_after_many_losses():
    wrong = ",".join(['{"@value": "x", "@language": "a b"}'] * 3_000)
    value = f'{{"@value": "y", "@type": "{RDF}langString"}}'
    with pytest.raises(ValueError, match='the value "y" has the datatype'):
        Graph().parse(data=f'{{"@id": "urn:s", "urn:p": [{wrong}, {value}]}}', format="json-ld")


def rdf_xml(properties, version=""):
    return (
        f'<rdf:RDF xmlns:rdf="{RDF}" xmlns:its="http://www.w3.org/2005/11/its" xmlns:e="urn:"'
        f'{version}><rdf:Description rdf:about="urn:s"><e:kept>k</e:kept>{properties}'
        "</rdf:Description></rdf:RDF>"
    )


TRIPLE = (
    '<e:p rdf:parseType="Triple"><rdf:Description rdf:about="urn:a"><e:q>z</e:q>'
    "</rdf:Description></e:p>"
)
VERSION = ' rdf:version="1.2" its:version="2.0"'


@pytest.mark.parametrize("make", [Graph, Dataset, Store])
@pytest.mark.parametrize("encode", [str, str.encode])
@pytest.mark.parametrize(
    ("properties", "version", "statements", "start", "end"),
    [
        (TRIPLE, "", 1, 'property "urn:p"', 'parseType="Triple" needs rdf:version="1.2" around it'),
        ('<e:p xml:lang="en" its:dir="rtl">x</e:p>', "", 2, 'direction "rtl"',
         'its:dir needs rdf:version="1.2" around it'),
        ('<e:p its:dir="ltr">x</e:p>', VERSION, 2, 'direction "ltr"', "its literal has no language"),
    ],
)  # fmt: skip
def test_what_rdf_xml_ignores_is_logged(
    make, encode, properties, version, statements, start, end, caplog
):
    data = make()
    data.parse(data=encode(rdf_xml(properties, version)), format="xml")
    assert len(data) == statements
    (record,) = caplog.records
    assert record.name == "rdflib_turbo"
    assert record.getMessage().startswith(f"RDF/XML {start} at line 1, byte ")
    assert record.getMessage().endswith(end)


def test_only_a_few_losses_of_rdf_xml_are_named(caplog):
    # The codec keeps 128 of them at one place.
    many = '<e:p xml:lang="en" its:dir="ltr">x</e:p>' + TRIPLE * 1_000
    Graph().parse(data=rdf_xml(many), format="xml")
    messages = [record.getMessage() for record in caplog.records]
    assert len(messages) == 7
    assert messages[5] == "995 more RDF/XML properties are ignored"


@pytest.mark.parametrize(
    "properties",
    [
        f'<e:p xml:lang="en" rdf:datatype="{RDF}HTML">x</e:p>',
        '<e:p xml:id="i">x</e:p>',
        "<e:p>x</e:p>",
    ],
)
def test_what_rdflib_ignores_in_rdf_xml_too_is_not_logged(properties, caplog):
    assert len(Graph().parse(data=rdf_xml(properties), format="xml")) == 2
    assert len(Graph().parse(data=rdf_xml(TRIPLE, VERSION), format="xml")) == 2
    assert not caplog.records


class Handler(logging.Handler):
    def __init__(self, action):
        super().__init__()
        self.action = action

    def handle(self, record):
        self.action()


def parsed_with(action, graph):
    handler = Handler(action)
    logger = logging.getLogger("rdflib_turbo")
    logger.addHandler(handler)
    try:
        graph.parse(data=document(BAD["relative"]), format="json-ld")
    finally:
        logger.removeHandler(handler)


@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_a_log_handler_cannot_break_the_parse(kind):
    def fail():
        raise RuntimeError("handler")

    graph = kind()
    parsed_with(fail, graph)
    assert len(graph) == 1


@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_a_log_handler_can_use_the_graph(kind):
    graph = kind()
    seen = []

    def use():
        seen.append(len(graph))
        graph.add((URIRef("urn:a"), URIRef("urn:b"), URIRef("urn:c")))

    parsed_with(use, graph)
    assert seen == [1]
    assert len(graph) == 2
