"""SHACL on an N3 text: what is inside a formula is no fact, as in pySHACL."""

import pyshacl
import pyshacl_turbo
import pytest
from rdflib import Namespace
from rdflib.graph import Graph as RDFLibGraph
from rdflib_turbo import _native

SH = Namespace("http://www.w3.org/ns/shacl#")
PREFIXES = "@prefix : <urn:e:> . @prefix sh: <http://www.w3.org/ns/shacl#> .\n"
SHAPES = {
    "count": "sh:property [ sh:path :v ; sh:minCount 1 ]",
    "kind": "sh:property [ sh:path :v ; sh:nodeKind sh:Literal ]",
    "sparql": 'sh:sparql [ sh:select "SELECT $this WHERE { $this <urn:e:v> ?v }" ]',
}
DOCUMENTS = {
    "the value is in a formula": ":a a :T . :doc :says { :a :v 1 } .",
    "another node is in a formula": ":a a :T ; :v 1 . :doc :says { :b a :T } .",
    "all is in a formula": ":doc :says { :b a :T } .",
    "a class is in a formula": (
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . :S rdfs:subClassOf :T . "
        ":a a :S . :doc :says { :b a :S } ."
    ),
    "the value is a formula": ":a a :T ; :v { :x :y :z } .",
    "the value is an empty formula": ":a a :T ; :v {} .",
    "the focus node is a formula": "{ :x :y :z } a :T .",
    "nested": ":a a :T . :doc :says { :b :says { :a :v 1 } } .",
}


def results(validate, data, shape, **options):
    """Conformance, and each result with formulas and blank nodes under one name."""
    conforms, report, _ = validate(
        PREFIXES + data,
        data_graph_format="n3",
        shacl_graph=PREFIXES + f":s a sh:NodeShape ; sh:targetClass :T ; {SHAPES[shape]} .",
        shacl_graph_format="turtle",
        **options,
    )

    def shown(term):
        # pySHACL gives a formula the text of its Python object as an IRI.
        return str(term) if str(term).startswith("urn:e:") else "node"

    return conforms, sorted(
        [sorted(map(shown, report.objects(result, name))) for name in (SH.focusNode, SH.value)]
        for result in report.objects(None, SH.result)
    )


@pytest.mark.parametrize("inference", ("none", "rdfs"))
@pytest.mark.parametrize("shape", SHAPES)
@pytest.mark.parametrize("name", DOCUMENTS)
def test_the_answer_is_that_of_pyshacl(name, shape, inference):
    expected = results(pyshacl.validate, DOCUMENTS[name], shape, inference=inference)
    assert results(pyshacl_turbo.validate, DOCUMENTS[name], shape, inference=inference) == expected


def test_a_formula_in_the_shapes_adds_no_shape():
    shapes = PREFIXES + (
        ":s a sh:NodeShape ; sh:targetNode :a . "
        ":doc :says { :s sh:property [ sh:path :v ; sh:minCount 1 ] } ."
    )
    data = RDFLibGraph().parse(data="<urn:e:a> <urn:e:p> 1 .", format="turtle")
    for validate in (pyshacl.validate, pyshacl_turbo.validate):
        assert validate(data, shacl_graph=shapes, shacl_graph_format="n3")[0] is True


def test_a_formula_is_a_blank_node_without_statements():
    text = PREFIXES + ":a :says { :x :y :z . :l :q {} } . { :x :p :o } => {} ."
    lines = _native.shacl.parse_rdf(text, "n3", None)[0].splitlines()
    assert len(lines) == 2
    assert lines[0].startswith("<urn:e:a> <urn:e:says> _:")
    assert lines[1].startswith("_:") and "log#implies> _:" in lines[1]
