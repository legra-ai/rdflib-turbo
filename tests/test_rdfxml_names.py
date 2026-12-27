"""RDF/XML contains only names that XML's grammar allows, or is not written."""

import io

import pytest
import rdflib
from rdflib import RDF, URIRef
from rdflib_turbo import Dataset, Graph

FORMATS = ("xml", "pretty-xml")
NAMESPACE = "http://e.org/n#"
CHARACTERS = (
    "a1_-.~!$&'()*+,;=/?@:\u00aa\u00b5\u00ba\u00b7\u00d7\u00f7\u00e9\u0370\u0384\u0301\u0387"
    "\u0903\u1fff\u203f\u2040\u20d0\u2160\u207f\u65e5\uff21\U0001f600\U00010400"
)
NAMES = [name for c in CHARACTERS for name in (c, f"{c}a", f"a{c}b", f"a{c}")]
NAMES += ["", "a%20b", "%41", "%41b", "%E6%97%A5", "a%aab", "a..b", "a...", "aµ%20(b)", "x&amp;b"]
SPLIT_LATER = ("µm", "aµb", "ªa", "a%20b", "a(b)c", "a&b", "aµ%20(b)c")
IMPOSSIBLE = ("µ", "ª", "aº", "1", "", "%41", "%E6%97%A5", "a%20")


def graph_of(*names, prefix="e", kind=Graph):
    graph = kind()
    graph.bind(prefix, NAMESPACE)
    for name in names:
        term = URIRef(NAMESPACE + name)
        graph.add((URIRef("urn:s"), term, URIRef("urn:o")))
        graph.add((URIRef("urn:s"), term, rdflib.Literal("x")))
        graph.add((URIRef("urn:t"), RDF.type, term))
    return graph


def written(graph, syntax):
    try:
        return graph.serialize(format=syntax)
    except ValueError:
        return None


def triples(kind, text):
    return set(kind().parse(data=text, format="xml").triples((None, None, None)))


def from_rdflib(name, syntax):
    """What RDFLib writes, unless that cannot be read or is another graph."""
    graph = graph_of(name, kind=rdflib.Graph)
    text = written(graph, syntax)
    try:
        return text if triples(rdflib.Graph, text or "") == set(graph) else None
    except Exception:
        return None


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("name", NAMES)
def test_every_name_reads_back_or_is_refused(syntax, name):
    graph = graph_of(name)
    text = written(graph, syntax)
    if text is None:
        assert from_rdflib(name, syntax) is None
    else:
        assert triples(Graph, text) == set(graph)


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("name", SPLIT_LATER)
def test_a_forbidden_name_is_split_later(syntax, name):
    graph = graph_of(name, "other", "a")
    text = graph.serialize(format=syntax)
    assert triples(rdflib.Graph, text) == triples(Graph, text) == set(graph)


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("name", IMPOSSIBLE)
@pytest.mark.parametrize("kind", (Graph, Dataset))
def test_an_impossible_name_writes_nothing(syntax, name, kind, tmp_path):
    graph = graph_of("good", name, kind=kind)
    target = tmp_path / "graph.rdf"
    target.write_text("before")
    stream = io.BytesIO()
    for destination in (None, target, str(target), stream):
        with pytest.raises(ValueError, match=r"RDF/XML|no valid way|split|valid URI"):
            graph.serialize(destination, format=syntax)
    assert target.read_text() == "before"
    assert stream.getvalue() == b""


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("prefix", ("1", "ª", "a/b", "-a", "."))
def test_a_forbidden_prefix_is_replaced(syntax, prefix):
    graph = graph_of("a", "µb", prefix=prefix)
    graph.add((URIRef("urn:s"), URIRef("http://other.org/c"), URIRef("urn:o")))
    text = graph.serialize(format=syntax)
    assert triples(rdflib.Graph, text) == set(graph)
    assert dict(graph.namespaces())[prefix] == URIRef(NAMESPACE)


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("name", NAMES)
def test_valid_output_is_that_of_rdflib(syntax, name):
    expected = from_rdflib(name, syntax)
    if expected is None:
        return
    # The two graphs give their statements in a different order.
    assert sorted(graph_of(name).serialize(format=syntax).split()) == sorted(expected.split())


@pytest.mark.parametrize("syntax", FORMATS)
def test_a_namespace_manager_of_rdflib_gives_the_same_names(syntax):
    graph = graph_of("µm")
    graph.namespace_manager = rdflib.namespace.NamespaceManager(rdflib.Graph())
    assert triples(rdflib.Graph, graph.serialize(format=syntax)) == set(graph)


@pytest.mark.parametrize("syntax", FORMATS)
def test_a_new_prefix_is_not_one_of_the_graph(syntax):
    graph = graph_of("µm")
    graph.bind("p1", "http://other.org/")
    text = graph.serialize(format=syntax)
    assert "<p2:m" in text
    assert triples(rdflib.Graph, text) == set(graph)


@pytest.mark.parametrize("syntax", FORMATS)
def test_an_empty_graph_is_that_of_rdflib(syntax):
    assert Graph().serialize(format=syntax) == rdflib.Graph().serialize(format=syntax)


@pytest.mark.parametrize("syntax", FORMATS)
def test_a_file_gets_the_same_text(syntax, tmp_path):
    graph = graph_of("µm", "other")
    target = tmp_path / "graph.rdf"
    graph.serialize(target, format=syntax)
    assert target.read_text(encoding="utf-8") == graph.serialize(format=syntax)
