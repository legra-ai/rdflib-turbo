"""Turtle, TriG and N3 contain only prefixed names that their grammar allows."""

import pytest
import rdflib
from rdflib import URIRef
from rdflib_turbo import Dataset, Graph

FORMATS = ("turtle", "longturtle", "trig", "n3")
NAMESPACE = "http://e.org/n#"
# One character of each kind, at the start, inside and at the end of a name.
CHARACTERS = (
    "a1_-.~!$&'()*+,;=/?@:\u00aa\u00b5\u00ba\u00b7\u00d7\u00f7\u00e9\u0370\u0384\u0301\u0387"
    "\u0903\u1fff\u203f\u2040\u20d0\u2160\u207f\u65e5\uff21\U0001f600\U00010400"
)
NAMES = [name for c in CHARACTERS for name in (c, f"{c}a", f"a{c}b", f"a{c}")]
NAMES += ["", "a%20b", "%41", "%E6%97%A5", "a%aab", "a..b", "a...", "µ.", "aµ%20(b)"]
FORBIDDEN = ("ª", "µ", "º", "aµb", "µm")
PREFIXES = ("1", "a.", "ª", "a/b", "a<b", "-a", ".")


def graph_of(names, prefix="e", kind=Graph):
    graph = kind()
    graph.bind(prefix, NAMESPACE)
    for name in names:
        term = URIRef(NAMESPACE + name)
        graph.add((term, term, term))
        graph.add((term, term, rdflib.Literal("x", datatype=term)))
    return graph


def read(text, syntax):
    syntax = "turtle" if syntax == "longturtle" else syntax
    graph = Dataset() if syntax == "trig" else Graph()
    return set(graph.parse(data=text, format=syntax).triples((None, None, None)))


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("name", NAMES)
def test_every_name_reads_back(syntax, name):
    graph = graph_of([name], kind=Dataset if syntax == "trig" else Graph)
    assert read(graph.serialize(format=syntax), syntax) == set(graph.triples((None, None, None)))


@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("prefix", PREFIXES)
def test_every_prefix_reads_back(syntax, prefix):
    graph = graph_of(["a", "b"], prefix, Dataset if syntax == "trig" else Graph)
    written = graph.serialize(format=syntax)
    assert read(written, syntax) == set(graph.triples((None, None, None)))
    assert "@prefix" not in written.replace("PREFIX", "@prefix") or f"{prefix}:" not in written


@pytest.mark.parametrize("name", FORBIDDEN)
def test_a_forbidden_name_is_a_full_iri(name):
    written = graph_of([name]).serialize(format="turtle")
    assert f"<{NAMESPACE}{name}>" in written
    assert "@prefix" not in written


def test_a_named_graph_with_a_forbidden_name_reads_back():
    dataset = Dataset()
    dataset.bind("e", NAMESPACE)
    term = URIRef(NAMESPACE + "a")
    dataset.graph(URIRef(NAMESPACE + "µ")).add((term, term, term))
    copy = Dataset().parse(data=dataset.serialize(format="trig"), format="trig")
    assert set(copy.quads()) == set(dataset.quads())


@pytest.mark.parametrize("name", ("%41", "%E6%97%A5"))
def test_a_namespace_is_not_cut_inside_a_percent_escape(name):
    written = graph_of([name]).serialize(format="turtle")
    assert "@prefix" not in written
    assert f"<{NAMESPACE}{name}>" in written


@pytest.mark.parametrize("syntax", FORMATS)
def test_other_names_are_written_as_rdflib_does(syntax):
    kinds = (Dataset, rdflib.Dataset) if syntax == "trig" else (Graph, rdflib.Graph)
    for name in NAMES:
        if not set(name) & set("ªµº") and not name.startswith("%"):
            ours, theirs = (graph_of([name], kind=kind).serialize(format=syntax) for kind in kinds)
            assert ours == theirs


def test_a_serializer_of_the_caller_is_used():
    class Own(rdflib.plugins.serializers.turtle.TurtleSerializer):
        def serialize(self, stream, base=None, encoding=None, **args):
            stream.write(b"own")

    key = ("own-turtle", rdflib.serializer.Serializer)
    rdflib.plugin._plugins[key] = type("Plugin", (), {"getClass": lambda self: Own})()
    try:
        assert Graph().serialize(format="own-turtle") == "own"
    finally:
        del rdflib.plugin._plugins[key]
    with pytest.raises(rdflib.plugin.PluginException, match="no-such-format"):
        Graph().serialize(format="no-such-format")
