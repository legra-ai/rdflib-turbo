"""Constraint queries against SHACL 1.0, appendix A.

Each has a form that is allowed or forbidden. The appendix also forbids a subquery that leaves
out a parameter or `$value` that it does not use. That cannot change its result, so it is allowed
here. pySHACL 0.40.2 finds forbidden forms by searching the text: it refuses a plain
`SELECT $this ?n` for the parameter that is missing, and accepts it after DISTINCT or an
aggregate.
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
