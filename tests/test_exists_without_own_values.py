"""What an EXISTS sees in a subquery of another EXISTS, in shapes.

It is a condition, so as in pySHACL it doesn't see the outer values that the subquery hides. But if
the pattern of the subquery gives no variable of its own a value, pySHACL hands over the whole outer
row, as the standard always does (SPARQL 1.1, section 18.6). The answers here are pySHACL's.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import SH
from rdflib_turbo import Graph

PREFIX = "PREFIX : <http://e/> "
# :a and :c have the value 1 for ?m, which something has for :r. :b has 2.
DATA = """@prefix : <http://e/> . :a :p 1 ; :q 1 . :b :p 2 ; :q 2 . :c :p 3 ; :q 1 .
    :m :t :C . :k :r 1 , :a ."""
# The subquery, and the nodes for which EXISTS and NOT EXISTS in it hold.
FORMS = {
    "outer-only": ("{} {{ ?this :p ?o FILTER {} {{ ?x :r ?m }} }}", "ac", "b"),
    "two-outer-patterns": (
        "{} {{ ?this :p ?o . ?this :q ?m FILTER {} {{ ?x :r ?m . ?x :r ?this }} }}",
        "a",
        "bc",
    ),
    "no-pattern": ("{} {{ FILTER {} {{ ?x :r ?m }} }}", "ac", "b"),
    "two-levels": (
        "{} {{ ?this :p ?o FILTER {} {{ ?this :p ?o FILTER EXISTS {{ ?x :r ?m }} }} }}",
        "ac",
        "b",
    ),
    "subquery-inside": (
        "{} {{ ?this :p ?o FILTER {} {{ {{ SELECT ?o {{ ?x :r ?m }} }} }} }}",
        "ac",
        "b",
    ),
    "optional-without-match": (
        "{} {{ ?this :p ?o OPTIONAL {{ ?this :none ?v }} FILTER {} {{ ?x :r ?m }} }}",
        "ac",
        "b",
    ),
    # Each row counts: only one of the two has a value of its own.
    "union": (
        "{} {{ {{ ?this :p ?o }} UNION {{ ?this :p ?v }} FILTER {} {{ ?x :r ?m }} }}",
        "abc",
        "b",
    ),
    # One value of its own is enough to hide ?m.
    "own-value": ("{} {{ ?this :p ?v FILTER {} {{ ?x :r ?m }} }}", "abc", ""),
    "own-value-of-bind": (
        "{} {{ ?this :p ?o BIND(1 AS ?v) FILTER {} {{ ?x :r ?m }} }}",
        "abc",
        "",
    ),
    "own-value-of-values": (
        "{} {{ ?this :p ?o VALUES ?v {{ 1 }} FILTER {} {{ ?x :r ?m }} }}",
        "abc",
        "",
    ),
}
CASES = [
    pytest.param(text, found, negated, id=f"{name}-{'not-' * negated}exists")
    for name, (text, *both) in FORMS.items()
    for negated, found in enumerate(both)
]


def where(text, returned, negated):
    subquery = text.format(f"SELECT {returned}", "NOT EXISTS" if negated else "EXISTS")
    return f"{{ ?this :p ?o . ?this :q ?m FILTER EXISTS {{ {subquery} }} }}"


def violations(shape):
    text = f"""@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
        :Shape a sh:NodeShape ; {shape} ."""
    _, report, _ = validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=text, format="turtle"),
        advanced=True,
    )
    return "".join(sorted({str(node)[-1] for node in report.objects(None, SH.focusNode)}))


@pytest.mark.parametrize(("text", "found", "negated"), CASES)
def test_target(text, found, negated):
    select = f"{PREFIX} SELECT ?this {where(text, '?o', negated)}"
    target = f"sh:target [ a sh:SPARQLTarget ; sh:select '''{select}''' ]"
    assert violations(f"{target} ; sh:nodeKind sh:Literal") == found


# $this is given from the start and never hidden, so there is always something left.
# A constraint can't have VALUES or a subquery without $this (SHACL, appendix A).
NOT_IN_CONSTRAINTS = {"two-outer-patterns", "subquery-inside", "own-value-of-values"}


@pytest.mark.parametrize("negated", [False, True])
@pytest.mark.parametrize(
    "text", [form[0] for name, form in FORMS.items() if name not in NOT_IN_CONSTRAINTS]
)
def test_constraint_and_rule(text, negated):
    found = "" if negated else "abc"
    select = f"{PREFIX} SELECT $this {where(text, '$this ?o', negated)}"
    assert violations(f"sh:targetNode :a, :b, :c ; sh:sparql [ sh:select '''{select}''' ]") == found
    rule = f"{PREFIX} CONSTRUCT {{ $this :new 1 }} {where(text, '?o', negated)}"
    assert (
        violations(f"""sh:targetNode :a, :b, :c ; sh:property [ sh:path :new ; sh:maxCount 0 ] ;
            sh:rule [ a sh:SPARQLRule ; sh:construct '''{rule}''' ]""")
        == found
    )
