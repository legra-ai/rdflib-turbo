"""An EXISTS in a group of its own only sees the values that the group has (SPARQL 1.1, 18.5).

RDFLib and pySHACL also hand it the values of the rows before the group. Graph and Dataset follow
RDFLib there, a Store and the SPARQL of shapes follow the standard.
"""

import pytest
from pyshacl_turbo import validate
from rdflib import SH
from rdflib_turbo import Graph, Store

PREFIX = "PREFIX : <http://e/> "
DATA = "@prefix : <http://e/> . :a :s 1 . :u :q 1 . :o :p :o ; :t :o ."
OUTER = "?this :s ?k . ?y :q ?k"
# No row has :u for ?w or for the object of :t, so an EXISTS that sees ?y would be false.
GROUPS = {
    "exists": (". { ?z :q ?k . FILTER EXISTS { ?w :t ?y } }", True),
    "not-exists": (". { ?z :q ?k . FILTER NOT EXISTS { ?w :t ?y } }", False),
    "two-levels": (
        ". { ?z :q ?k . FILTER NOT EXISTS { ?w :t ?v FILTER NOT EXISTS { ?w :t ?y } } }",
        True,
    ),
    "in-optional": (
        "OPTIONAL { { ?z :q ?k . FILTER NOT EXISTS { ?w :t ?y } } BIND(1 AS ?h) } "
        "FILTER(BOUND(?h))",
        False,
    ),
    "not-bound": (
        "OPTIONAL { { ?z :q ?k . FILTER EXISTS { ?w :t ?y } } BIND(1 AS ?h) } FILTER(!BOUND(?h))",
        False,
    ),
    "union": (
        ". { { ?z :q ?k . FILTER NOT EXISTS { ?w :t ?y } } UNION { ?z :none ?k } }",
        False,
    ),
    "bind": (". { ?z :q ?k . BIND(EXISTS { ?w :t ?y } AS ?e) } FILTER(?e)", True),
    "own-value": (". { ?z :q ?k . FILTER NOT EXISTS { ?z :t ?k } }", True),
    "subquery": (". { ?z :q ?k . FILTER EXISTS { SELECT ?this ?w { ?w :t ?y } } }", True),
}


def loaded(owner):
    data = owner()
    data.parse(data=DATA, format="turtle")
    return data


def violates(shape):
    text = f"@prefix : <http://e/> . @prefix sh: <http://www.w3.org/ns/shacl#> . :S a sh:NodeShape ; {shape} ."
    _, report, _ = validate(
        loaded(Graph), shacl_graph=Graph().parse(data=text, format="turtle"), advanced=True
    )
    return bool(list(report.objects(None, SH.focusNode)))


@pytest.mark.parametrize(("group", "matches"), GROUPS.values(), ids=GROUPS)
def test_store(group, matches):
    store = loaded(Store)
    assert len(list(store.query(f"{PREFIX} SELECT * {{ {OUTER} {group} }}"))) == matches
    store.update(f"{PREFIX} DELETE {{ ?y :q ?k }} WHERE {{ {OUTER} {group} }}")
    assert len(list(store.query(f"{PREFIX} SELECT * {{ ?y :q ?k }}"))) == (not matches)


# The EXISTS never sees ?y, but the rows after the group have it. Each gives (?this, ?y, ?z).
MORE = "@prefix : <http://e/> . :b :s 2 . :v :q 2 . :v :r :v . :u :r :o ."
KEPT = {
    "after-the-group": "{ ?z :q ?k . FILTER EXISTS { ?w :t ?y } }",
    "nested-groups": "{ ?z :q ?k . { ?z :q ?k . FILTER EXISTS { ?w :t ?y } } FILTER EXISTS { ?w :t ?y } }",
    "two-groups": "{ ?z :q ?k . FILTER EXISTS { ?w :t ?y } } { ?z :q ?k . FILTER EXISTS { ?v :t ?y } }",
    "in-optional": "OPTIONAL { { ?z :q ?k . FILTER EXISTS { ?w :t ?y } } }",
    "bind": "{ ?z :q ?k . BIND(EXISTS { ?w :t ?y } AS ?e) } FILTER(?e)",
    "used-afterwards": "{ ?z :q ?k . FILTER EXISTS { ?w :t ?y } } ?y :r ?r",
    "condition-afterwards": "{ ?z :q ?k . FILTER EXISTS { ?w :t ?y } } FILTER(?y = ?z)",
}


@pytest.mark.parametrize("group", KEPT.values(), ids=KEPT)
def test_the_rows_keep_the_value_that_the_group_does_not_see(group):
    store = loaded(Store)
    store.parse(data=MORE, format="turtle")
    rows = store.query(f"{PREFIX} SELECT ?this ?y ?z {{ {OUTER} {group} }}")
    assert sorted("".join(str(term)[-1] for term in row) for row in rows) == ["auu", "bvv"]


@pytest.mark.parametrize(
    ("group", "found"),
    [
        # Both sides have ?y: only :v is its own :r. The EXISTS uses ?this, which is hidden.
        ("{ ?z :q ?k . ?z :r ?y . FILTER EXISTS { ?w :t ?this } }", ["bvv"]),
        ("OPTIONAL { { ?z :q ?k . ?z :r ?y . FILTER EXISTS { ?w :t ?this } } }", ["auN", "bvv"]),
        ("{ ?z :q ?k . BIND(:v AS ?y) FILTER EXISTS { ?w :t ?this } }", ["bvv"]),
        ("{ ?z :q ?k OPTIONAL { ?z :r ?y } FILTER EXISTS { ?w :t ?this } }", ["bvv"]),
        # The EXISTS uses a ?y that the group may have. Without one, any :t will do.
        ("{ ?z :q ?k OPTIONAL { ?z :none ?y } FILTER EXISTS { ?w :t ?y } }", ["auu", "bvv"]),
        ("{ ?z :q ?k OPTIONAL { ?z :r ?y } FILTER EXISTS { ?w :t ?y } }", []),
    ],
)
def test_a_value_of_the_group_must_fit_the_row(group, found):
    store = loaded(Store)
    store.parse(data=MORE, format="turtle")
    rows = store.query(f"{PREFIX} SELECT ?this ?y ?z {{ {OUTER} {group} }}")
    names = ("".join("N" if term is None else str(term)[-1] for term in row) for row in rows)
    assert sorted(names) == found


@pytest.mark.parametrize(("group", "matches"), GROUPS.values(), ids=GROUPS)
def test_shapes(group, matches):
    query = f"{PREFIX} SELECT $this {{ {OUTER} {group} }}"
    assert violates(f"sh:targetNode :a ; sh:sparql [ sh:select '''{query}''' ]") == matches
    target = f"[ a sh:SPARQLTarget ; sh:select '''{query}''' ]"
    assert violates(f"sh:target {target} ; sh:not [ sh:nodeKind sh:IRI ]") == matches


def test_a_graph_answers_as_rdflib():
    for name, rows in (("exists", 0), ("not-exists", 1)):
        query = f"{PREFIX} SELECT * {{ {OUTER} {GROUPS[name][0]} }}"
        assert len(loaded(Graph).query(query)) == rows
