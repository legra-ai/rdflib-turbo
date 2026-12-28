"""Constraint queries with the variables that SHACL gives a value.

The variables are `$this`, `$value`, the parameters, `$currentShape` and `$shapesGraph`. The SHACL
1.2 draft joins the values to each basic graph pattern. So they hold in every subquery, which need
not return them, and VALUES is forbidden only for these variables. SHACL 1.0, appendix A, refuses
every VALUES and every subquery that leaves one out, and so does pySHACL where it finds them.
"""

import json
from pathlib import Path

import pyshacl_turbo
import pytest
from pyshacl_turbo.errors import ValidationFailure
from rdflib import Graph
from rdflib.namespace import SH

FORMS = json.loads((Path(__file__).parent / "fixtures/shacl_prebound_queries.json").read_text())
DATA = "@prefix : <http://e/> . :a a :T ; :p 1, 2 . :b a :T ; :p 1 ."
SHAPES = """
@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<http://e/> sh:declare [ sh:prefix "" ; sh:namespace "http://e/"^^xsd:anyURI ] .
:S a sh:NodeShape ; sh:targetClass :T .
"""


def shapes(form):
    query = f'sh:prefixes <http://e/> ; sh:{form["kind"]} """{form["query"]}"""'
    if not form["component"]:
        return f"{SHAPES} :S sh:sparql [ {query} ] ."
    validator = (
        "sh:validator [ a sh:SPARQLAskValidator"
        if form["kind"] == "ask"
        else "sh:nodeValidator [ a sh:SPARQLSelectValidator"
    )
    return f"""{SHAPES} :S :lim 1 .
        :C a sh:ConstraintComponent ; sh:parameter [ sh:path :lim ] ; {validator} ; {query} ] ."""


@pytest.mark.parametrize("form", FORMS, ids=[form["name"] for form in FORMS])
def test_a_query_is_refused_only_if_its_form_is_forbidden(form):
    conforms, report, _ = pyshacl_turbo.validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=shapes(form), format="turtle"),
    )
    assert conforms is False
    if form["allowed"]:
        focus = sorted(str(node)[-1] for node in report.objects(None, SH.focusNode))
        assert ",".join(focus) == form["violations"]
    else:
        assert isinstance(report, ValidationFailure), form["rule"]
        assert "parse error" not in str(report)
