"""A subquery in EXISTS sees the row outside, also for a variable that it doesn't return.

SPARQL 1.1, section 18.6 (substitute). pySHACL gives the same answers, except where noted.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import SH, URIRef
from rdflib_turbo import Graph, Store

PREFIX = "PREFIX : <http://e/> "
SHAPES = (
    "@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> . :Shape a sh:NodeShape ; "
)
# Of the type C, :m has 1 for :q and :k has 2. Only :b is a D.
DATA = """@prefix : <http://e/> . :a :p 1 . :b :p 2 ; a :D . :c :p 3 .
    :m a :C ; :q 1 . :k a :C ; :q 2 . :j :q 2 ."""
# What EXISTS asks for the node ?this with the value ?o, and the nodes for which that is true. The
# subquery returns ?this only where the test says so, and ?o only in "filter-returned".
SUBQUERIES = {
    "node": ("SELECT {} ?x {{ ?x a :C . ?this a :D }}", "b"),
    "value": ("SELECT {} ?x {{ ?x :q ?o }}", "ab"),
    "distinct": ("SELECT DISTINCT {} ?x {{ ?x :q ?o }}", "ab"),
    "order": ("SELECT {} ?x {{ ?x :q ?o }} ORDER BY ?x LIMIT 1", "ab"),
    "offset": ("SELECT {} ?x {{ ?x :q ?o }} ORDER BY ?x LIMIT 1 OFFSET 1", "b"),
    "having": (
        "SELECT {0} ?v (COUNT(?x) AS ?n) {{ ?x :q ?o BIND(1 AS ?v) }} "
        "GROUP BY {0} ?v HAVING(COUNT(?x) > 1)",
        "b",
    ),
    "nested": ("SELECT {0} ?x {{ ?x a ?c {{ SELECT {0} ?x {{ ?x :q ?o }} }} }}", "ab"),
    "path": ("SELECT {} ?x {{ ?x :q+ ?o }}", "ab"),
    "minus": ("SELECT {} ?x {{ ?x a :C MINUS {{ ?x :q ?o }} }}", "abc"),
}
# pySHACL gives an empty group without a match, and its conditions never see a value from outside. By
# section 18.5.1 there is no group, and by 18.6 a condition sees what the subquery returns.
DIFFERENT = {
    "filter-returned": ("SELECT {} ?x ?o {{ ?x :q ?o FILTER(?o = 1) }}", "a"),
    "group": ("SELECT {0} ?x (COUNT(*) AS ?n) {{ ?x :q ?o }} GROUP BY {0} ?x", "ab"),
}
# A condition on a value that the subquery does not return: what shapes find, as pySHACL and
# RDFLib, and what a Store finds, as section 18.6 says.
CONDITIONS = {
    "filter": ("SELECT {} ?x {{ ?x a :C FILTER(?o = 1) }}", "", "a"),
    "filter-with-pattern": ("SELECT {} ?x {{ ?x :q ?o FILTER(?o = 1) }}", "", "a"),
    "exists": ("SELECT {} ?x {{ ?x a :C FILTER EXISTS {{ ?x :q ?o }} }}", "abc", "ab"),
}
IN_SHAPES = {name: (subquery, found) for name, (subquery, found, _) in CONDITIONS.items()}
IN_STORE = {name: (subquery, found) for name, (subquery, _, found) in CONDITIONS.items()}


def cases(subqueries):
    return [
        pytest.param(*case, negated, id=f"{'not-' * negated}{name}")
        for name, case in subqueries.items()
        for negated in (False, True)
    ]


CASES = cases({**SUBQUERIES, **DIFFERENT, **IN_SHAPES})


def where(subquery, returned, negated):
    condition = "NOT EXISTS" if negated else "EXISTS"
    return f"{{ ?this :p ?o FILTER {condition} {{ {subquery.format(returned)} }} }}"


def expected(found, negated):
    return "".join(sorted(set("abc") - set(found))) if negated else found


def violations(shape):
    _, report, _ = validate(
        Graph().parse(data=DATA, format="turtle"),
        shacl_graph=Graph().parse(data=SHAPES + shape, format="turtle"),
        advanced=True,
    )
    return "".join(sorted({str(node)[-1] for node in report.objects(None, SH.focusNode)}))


@pytest.mark.parametrize(("subquery", "found", "negated"), CASES)
@pytest.mark.parametrize("returned", ["", "?this"])
def test_target(subquery, found, negated, returned):
    text = f"{PREFIX} SELECT ?this {where(subquery, returned, negated)}"
    shape = f"""sh:not [ sh:nodeKind sh:IRI ] ;
        sh:target [ a sh:SPARQLTarget ; sh:select '''{text}''' ] ."""
    assert violations(shape) == expected(found, negated)


# SHACL does not allow MINUS in a constraint (appendix A).
@pytest.mark.parametrize(
    ("subquery", "found", "negated"), [case for case in CASES if "minus" not in case.id]
)
def test_constraint(subquery, found, negated):
    text = f"{PREFIX} SELECT $this {where(subquery, '$this', negated)}"
    shape = f"sh:targetNode :a, :b, :c ; sh:sparql [ sh:select '''{text}''' ] ."
    assert violations(shape) == expected(found, negated)


@pytest.mark.parametrize(("subquery", "found", "negated"), CASES)
@pytest.mark.parametrize("returned", ["", "$this"])
def test_rule(subquery, found, negated, returned):
    text = f"{PREFIX} CONSTRUCT {{ $this :new 1 }} {where(subquery, returned, negated)}"
    shape = f"""sh:targetNode :a, :b, :c ; sh:property [ sh:path :new ; sh:maxCount 0 ] ;
        sh:rule [ a sh:SPARQLRule ; sh:construct '''{text}''' ] ."""
    assert violations(shape) == expected(found, negated)


@pytest.mark.parametrize(
    ("subquery", "found", "negated"), cases({**SUBQUERIES, **DIFFERENT, **IN_STORE})
)
def test_query_and_update_of_a_store(subquery, found, negated):
    store = Store()
    store.parse(data=DATA, format="turtle")
    pattern, found = where(subquery, "", negated), expected(found, negated)

    def nodes(text):
        return "".join(sorted(str(row[0])[-1] for row in store.query(PREFIX + text)))

    assert nodes(f"SELECT ?this {pattern}") == found
    store.update(f"{PREFIX} DELETE {{ ?this :p ?o }} WHERE {pattern}")
    assert nodes("SELECT ?this { ?this :p ?o }") == expected(found, True)


def test_an_update_of_a_store_keeps_what_the_condition_excludes():
    store = Store()
    store.parse(data=DATA, format="turtle")
    subquery = "SELECT ?x { ?x :q ?o FILTER(?o = 1) }"
    store.update(
        f"{PREFIX} DELETE {{ ?s :p ?o }} WHERE {{ ?s :p ?o FILTER NOT EXISTS {{ {subquery} }} }}"
    )
    rows = store.query(f"{PREFIX} SELECT ?s {{ ?s :p ?o }}")
    assert [str(row[0]) for row in rows] == ["http://e/a"]


@pytest.mark.parametrize("name", [*SUBQUERIES, *IN_SHAPES])
def test_queries_and_updates_of_a_graph_answer_as_before(name):
    subquery, found = {**SUBQUERIES, **IN_SHAPES}[name]
    graph = Graph().parse(data=DATA, format="turtle")
    pattern = where(subquery, "", False)
    rows = graph.query(f"{PREFIX} SELECT ?this {pattern}")
    assert "".join(sorted(str(row[0])[-1] for row in rows)) == found
    graph.update(f"{PREFIX} DELETE {{ ?this :p ?o }} WHERE {pattern}")
    left = graph.subjects(URIRef("http://e/p"))
    assert "".join(sorted(str(node)[-1] for node in left)) == expected(found, True)
