"""Every writer keeps the text and the datatype of a number or a boolean."""

import itertools
import json
import subprocess
import sys
from decimal import Decimal

import pytest
import rdflib
from rdflib import XSD, BNode, Literal, URIRef
from rdflib.collection import Collection
from rdflib_turbo import Dataset, Graph, TripleTerm

from .reference_warnings import DEFAULT_CONTEXT

pytestmark = DEFAULT_CONTEXT

S, P = URIRef("urn:e:s"), URIRef("urn:e:p")
SHORT_FORMS = ("turtle", "longturtle", "trig", "n3")
FORMATS = (*SHORT_FORMS, "nt", "nquads", "xml", "pretty-xml")
SIGNS = ("", "+", "-")
NUMBERS = ("0", "1", "007", "1.", ".5", "1.5", "1.50", "0.123456789", "1e3", "1E3", "1.5e-07")
NUMBERS += (".5E1", "1.e2", "1e400", "123456789012345678901234567890")
TEXTS = [sign + number for sign, number in itertools.product(SIGNS, NUMBERS)]
TEXTS += [f"{text}{space}" for text in ("1", "1.5", "true") for space in (" ", "\n", "\t")]
TEXTS += [" 1", " 1.5", " true", "", " ", "+", "-", ".", "e", "1e", "1,5", "1_000", "0x1", "\u0661"]
TEXTS += ["true", "false", "True", "TRUE", "FALSE", "yes", "a b", '"', "\\", "'"]
TEXTS += ["INF", "-INF", "+INF", "NaN", "inf", "-inf", "nan", "Infinity", "-Infinity", "infinity"]
# Python's text of a value that was never read. RDFLib writes the name of XSD instead.
PYTHON_NAMES = {"inf": "INF", "-inf": "-INF", "nan": "NaN", "Infinity": "INF", "-Infinity": "-INF"}
DATATYPES = (XSD.boolean, XSD.integer, XSD.decimal, XSD.double, XSD.float)


def expected(text, datatype, syntax):
    """The text that is read back. RDFLib writes some decimals and doubles in its own way."""
    if syntax not in SHORT_FORMS:
        return text
    if datatype in (XSD.decimal, XSD.double, XSD.float) and text in PYTHON_NAMES:
        return PYTHON_NAMES[text]
    digits = text.lstrip("+-")
    if datatype == XSD.decimal and digits.isascii() and digits.isdigit() and text[-1:].isdigit():
        return text + ".0" if len(text) - len(digits) < 2 else text
    if datatype == XSD.double:
        short = Literal(text, datatype=datatype, normalize=False)._literal_n3(use_plain=True)
        if not short.startswith('"') and text.strip("+-0123456789.eE") == "":
            return short if float(short) == float(text) else text
    return text


def quoted(text, datatype):
    return Literal(text, datatype=datatype, normalize=False)


def read(text, syntax):
    graph = Dataset() if syntax in ("trig", "nquads") else Graph()
    names = {"longturtle": "turtle", "pretty-xml": "xml"}
    graph.parse(data=text, format=names.get(syntax, syntax))
    return graph


def terms(graph):
    return {
        (str(term), term.datatype)
        for triple in graph.triples((None, None, None))
        for term in triple
        if isinstance(term, Literal)
    }


@pytest.mark.filterwarnings("ignore:Serializing weird numerical")
@pytest.mark.parametrize("syntax", FORMATS)
@pytest.mark.parametrize("datatype", DATATYPES)
def test_text_and_datatype_survive(datatype, syntax):
    for text in TEXTS:
        graph = Dataset() if syntax in ("trig", "nquads") else Graph()
        graph.add((S, P, quoted(text, datatype)))
        written = graph.serialize(format=syntax)
        found = expected(text, datatype, syntax)
        assert terms(read(written, syntax)) == {(found, datatype)}, (text, written)


@pytest.mark.filterwarnings("ignore:Serializing weird numerical")
@pytest.mark.parametrize("syntax", SHORT_FORMS)
def test_text_and_datatype_survive_in_a_list_and_next_to_other_values(syntax):
    graph = Dataset() if syntax == "trig" else Graph()
    literals = [quoted(text, datatype) for datatype in DATATYPES for text in TEXTS]
    head = BNode()
    Collection(graph.default_graph if syntax == "trig" else graph, head, literals)
    graph.add((S, P, head))
    for literal in literals:
        if str(literal).lower() != "nan":  # RDFLib cannot sort NaN next to a decimal.
            graph.add((S, P, literal))
    found = {(expected(str(x), x.datatype, syntax), x.datatype) for x in literals}
    assert terms(read(graph.serialize(format=syntax), syntax)) == found


@pytest.mark.parametrize("syntax", ("turtle", "longturtle", "trig"))
def test_text_and_datatype_survive_in_a_triple_term(syntax):
    for text, datatype in itertools.product(TEXTS, DATATYPES):
        graph = Dataset() if syntax == "trig" else Graph()
        term = TripleTerm(S, P, quoted(text, datatype))
        graph.add((S, P, term))
        ((_, _, found),) = read(graph.serialize(format=syntax), syntax).triples((None, P, None))
        numbers = (XSD.decimal, XSD.double, XSD.float)
        text = PYTHON_NAMES.get(text, text) if datatype in numbers else text
        assert (str(found.object), found.object.datatype) == (text, datatype)


@pytest.mark.parametrize("nested", (False, True))
@pytest.mark.parametrize("syntax", SHORT_FORMS)
def test_strings_survive(syntax, nested):
    if nested and syntax == "n3":
        pytest.skip("N3 is written without triple terms")
    graph = Dataset() if syntax == "trig" else Graph()
    literals = {
        Literal("".join(characters), lang="en" if len(characters) % 2 else None)
        for length in range(6)
        for characters in itertools.product('"\\\n\ra', repeat=length)
    }
    for literal in literals:
        graph.add((S, P, TripleTerm(S, P, literal) if nested else literal))
    found = read(graph.serialize(format=syntax), syntax).triples((None, None, None))
    assert {o.object if nested else o for _, _, o in found} == literals


@pytest.mark.parametrize("syntax", SHORT_FORMS)
def test_output_is_rdflibs_for_text_that_rdflib_would_write(syntax):
    values = [True, False, 0, 1, -7, 1.0, 1.5, 2e300, float("inf"), float("nan"), "text"]
    literals = [Literal(value) for value in values]
    literals += [Literal(text, datatype=XSD.decimal) for text in ("1", "1.5", "-0.25", "100")]
    for literal in literals:
        ours, reference = (
            (Dataset(), rdflib.Dataset()) if syntax == "trig" else (Graph(), rdflib.Graph())
        )
        for graph in (ours, reference):
            graph.add((S, P, literal))
        assert ours.serialize(format=syntax) == reference.serialize(format=syntax)


@pytest.mark.parametrize("number", (float, Decimal))
@pytest.mark.parametrize("dataset", (False, True))
@pytest.mark.parametrize("context", (None, {"p": "urn:e:p"}))
def test_json_ld_writes_doubles_that_are_no_json_numbers_as_text(
    context, dataset, number, monkeypatch
):
    # owlrl binds Decimal for as long as the process runs.
    monkeypatch.setitem(rdflib.term._toPythonMapping, XSD.double, number)

    def fail(constant):
        raise AssertionError(f"{constant} is no JSON")

    for text in ("INF", "-INF", "+INF", "NaN", "1e400", "inf", "-inf", "nan", "x", "1.5"):
        graph = Dataset() if dataset else Graph()
        graph.add((S, P, quoted(text, XSD.double)))
        written = graph.serialize(format="json-ld", context=context)
        json.loads(written, parse_constant=fail)
        found = {**PYTHON_NAMES, "1.5": "1.5E0" if number is float else "1.5"}.get(text, text)
        kind = Dataset if dataset else Graph
        assert terms(kind().parse(data=written, format="json-ld")) == {(found, XSD.double)}
        ((_, _, value),) = rdflib.Graph().parse(data=written, format="json-ld")
        assert value.datatype == XSD.double


def test_json_ld_of_rdflib_itself_stays_as_it_is():
    script = (
        "import rdflib, rdflib_turbo\n"
        "from rdflib import Literal, URIRef as U\n"
        "print(rdflib.Graph().add((U('urn:s'), U('urn:p'), Literal(float('inf'))))"
        ".serialize(format='json-ld'))"
    )
    result = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
    assert "Infinity" in result.stdout or "null" in result.stdout, result.stderr
