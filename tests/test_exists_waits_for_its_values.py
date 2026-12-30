"""A condition with EXISTS waits for every value that a subquery in it uses.

The subquery only returns ?this, which the first pattern gives. It also uses ?o of a later one.
SPARQL 1.1, section 18.6, replaces both, so the condition can't be evaluated before ?o is known.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import SH
from rdflib_turbo import Dataset, Graph, Store

PREFIX = "PREFIX : <http://e/> "
# Only the owner of :a has :left.
DATA = """@prefix : <http://e/> . :a :type :Doc ; :owner :p1 . :b :type :Doc ; :owner :p2 .
    :p1 :left 2020 . :p2 :stays 1 ."""
SUBQUERIES = {
    "plain": "SELECT ?this { ?o :left ?y }",
    "distinct": "SELECT DISTINCT ?this { ?o :left ?y }",
    "order": "SELECT ?this { ?o :left ?y } ORDER BY ?y LIMIT 1",
    "group": "SELECT ?this { ?o :left ?y } GROUP BY ?this",
    "having": "SELECT ?this { ?o ?p ?y } GROUP BY ?this HAVING(SUM(?y) > 1)",
    "aggregate": "SELECT ?this { ?x :left ?y } GROUP BY ?this HAVING(SAMPLE(?o) = MIN(?x))",
    "nested": "SELECT ?this { ?this :type :Doc { SELECT ?this { ?o :left ?y } } }",
}
# What the standard gives, where a condition or an EXISTS in the subquery uses ?o. SHACL follows
# RDFLib there, in which those don't see it.
IN_STORE = {
    **SUBQUERIES,
    "condition": "SELECT ?this { ?x :left ?y FILTER(?x = ?o) }",
    "order-by": "SELECT ?this { { SELECT ?x { ?x :type|:left ?y } ORDER BY DESC(?x = ?o) LIMIT 1 } "
    "?x :left ?z }",
    "exists": "SELECT ?this { ?this :type :Doc FILTER EXISTS { SELECT ?this { ?o :left ?y } } }",
}
# Each finds the nodes for which the condition is true.
OUTER = {
    "two-patterns": "?this :type :Doc . ?this :owner ?o FILTER {}",
    "other-order": "?this :owner ?o . ?this :type :Doc FILTER {}",
    "three-patterns": "?this :type :Doc . ?this :owner ?q . ?q ^:owner/:owner ?o FILTER {}",
    "braces": "?this :type :Doc . {{ ?this :owner ?o }} FILTER {}",
    "value-from-optional": "?this :type :Doc OPTIONAL {{ ?this :owner ?o }} FILTER {}",
    "in-optional": "?this :type :Doc OPTIONAL {{ ?this :owner ?o FILTER {} }} FILTER(BOUND(?o))",
    "outside-optional": "?this :type :Doc ; :owner ?o "
    "OPTIONAL {{ ?this :type ?t FILTER {} }} FILTER(BOUND(?t))",
    "bind": "?this :type :Doc . ?this :owner ?o BIND({} AS ?e) FILTER(?e)",
    "value-from-bind": "?this :type :Doc . ?this :owner ?q BIND(?q AS ?o) FILTER {}",
    "nested": "?this :type :Doc . ?this :owner ?o FILTER EXISTS {{ ?this :type :Doc FILTER {} }}",
    "union": "?this :type :Doc . {{ ?this :owner ?o }} UNION {{ ?this :none ?o }} FILTER {}",
    "minus": "?this :type :Doc . ?this :owner ?o MINUS {{ ?this :none ?o }} FILTER {}",
}


def conditions(subqueries):
    return [
        pytest.param(
            f"{'NOT ' * negated}EXISTS {{ {text} }}", "ab"[negated], id=f"{name}-{negated}"
        )
        for name, text in subqueries.items()
        for negated in (False, True)
    ]


def loaded(owner):
    data = owner()
    data.parse(data=DATA, format="turtle")
    return data


def names(terms):
    return "".join(sorted(str(term)[-1] for term in terms))


def violations(shape):
    text = f"""@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> .
        :Shape a sh:NodeShape ; {shape} ."""
    _, report, _ = validate(
        loaded(Graph), shacl_graph=Graph().parse(data=text, format="turtle"), advanced=True
    )
    return names(set(report.objects(None, SH.focusNode)))


@pytest.mark.parametrize("outer", OUTER.values(), ids=OUTER)
@pytest.mark.parametrize(("condition", "found"), conditions(IN_STORE))
def test_store(outer, condition, found):
    store = loaded(Store)
    where = outer.format(condition)
    assert names(row[0] for row in store.query(f"{PREFIX} SELECT ?this {{ {where} }}")) == found
    store.update(f"{PREFIX} DELETE {{ ?this :owner ?any }} WHERE {{ {where} ?this :owner ?any }}")
    kept = store.query(f"{PREFIX} SELECT ?this {{ ?this :owner ?o }}")
    assert names(row[0] for row in kept) == "ab".replace(found, "")


@pytest.mark.parametrize("owner", [Graph, Dataset])
@pytest.mark.parametrize(("condition", "found"), conditions(SUBQUERIES))
def test_graph_and_dataset(owner, condition, found):
    data = loaded(owner)
    where = OUTER["two-patterns"].format(condition)
    assert names(row[0] for row in data.query(f"{PREFIX} SELECT ?this {{ {where} }}")) == found


@pytest.mark.parametrize(("condition", "found"), conditions(SUBQUERIES))
@pytest.mark.parametrize("outer", ["two-patterns", "in-optional", "bind", "nested"])
def test_shapes(outer, condition, found):
    where = OUTER[outer].format(condition)
    select = f"{PREFIX} SELECT $this {{ {where} }}"
    assert violations(f"sh:targetNode :a, :b ; sh:sparql [ sh:select '''{select}''' ]") == found
    target = f"sh:target [ a sh:SPARQLTarget ; sh:select '''{select}''' ]"
    assert violations(f"{target} ; sh:nodeKind sh:Literal") == found
    rule = f"{PREFIX} CONSTRUCT {{ $this :new 1 }} WHERE {{ {where} }}"
    assert (
        violations(f"""sh:targetNode :a, :b ; sh:property [ sh:path :new ; sh:maxCount 0 ] ;
            sh:rule [ a sh:SPARQLRule ; sh:construct '''{rule}''' ]""")
        == found
    )


@pytest.mark.parametrize("levels", [1, 2, 3])
@pytest.mark.parametrize("returned", ["?this", "?this ?o"])
def test_a_value_can_come_through_several_subqueries(levels, returned):
    # Every level returns ?o, except the outermost one if the test says so.
    pattern = "?this :type :Doc ; :owner ?o"
    for _ in range(levels):
        pattern = f"{{ SELECT ?this ?o {{ {pattern} }} }}"
    exists = "EXISTS { SELECT ?this { ?o :left ?y } }"
    where = f"{{ SELECT {returned} {{ {pattern} }} }} FILTER {exists}"
    found = names(row[0] for row in loaded(Store).query(f"{PREFIX} SELECT ?this {{ {where} }}"))
    assert found == ("a" if "?o" in returned else "ab")


def test_a_value_of_the_subquery_itself_stays_hidden():
    # ?o of the subquery outside is another variable than ?o in the EXISTS. No outer row gives that
    # a value, so the EXISTS is true for every row.
    store = loaded(Store)
    where = "{ SELECT ?this { ?this :owner ?o } } FILTER EXISTS { SELECT ?this { ?o :left ?y } }"
    assert names(row[0] for row in store.query(f"{PREFIX} SELECT ?this {{ {where} }}")) == "ab"


def test_an_update_keeps_every_owner_if_only_something_else_left():
    # 0.2.79 deletes nothing by luck: ?s has no value in the condition there.
    store = Store()
    store.parse(data=DATA.replace(":p1 :left", ":other :left"), format="turtle")
    exists = "EXISTS { SELECT ?t { ?o :left ?y FILTER(?s != :zz) } }"
    where = f"?s :type ?t . ?s :owner ?o FILTER {exists}"
    store.update(f"{PREFIX} DELETE {{ ?s :owner ?o }} WHERE {{ {where} }}")
    kept = store.query(f"{PREFIX} SELECT ?s {{ ?s :owner ?o }}")
    assert names(row[0] for row in kept) == "ab"
