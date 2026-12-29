"""A nested group that gives `?g` a value keeps only the rows with that value (SPARQL 1.1, 18.5).

`BIND` and a subquery can give a variable another value than the rows around them have. Such
rows do not join. Earlier versions kept them, so an update changed every named graph.
"""

import pytest
import rdflib.graph
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Store

OLD = "GRAPH ?g { ?s ?p ?o }"
NEW = "GRAPH ?g { ?s :new ?o }"
E = "urn:"
# NAME stands for the graph that the group names.
BOUND = "{ BIND(NAME AS ?g) }"
SELECTED = "{ SELECT ?g { BIND(NAME AS ?g) } }"
GIVEN = [
    None,
    {"unused": Literal(1)},
    {"g": URIRef("urn:g1")},
    {"g": URIRef("urn:g2")},
    {"s": URIRef("urn:b")},
]


def filled(dataset):
    # RDFLib cannot insert into the default graph of a dataset with an update.
    for graph, s, o in ((None, "a", 1), ("g1", "b", 2), ("g2", "c", 3)):
        view = dataset.graph(URIRef(E + graph)) if graph else dataset.default_context
        view.add((URIRef(E + s), URIRef(E + "p"), Literal(o)))
    return dataset


def statements(dataset):
    return {
        (str(s).removeprefix("urn:"), str(p).removeprefix("urn:"), o.toPython())
        for s, p, o, _ in dataset.quads()
    }


def rows(dataset, query, given=None):
    result = dataset.query(query, initBindings=given)
    return sorted(
        " ".join(
            sorted(f"{name}={value}".replace("urn:", "") for name, value in row.asdict().items())
        )
        for row in result
    )


@pytest.mark.parametrize("on_disk", [False, True])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
@pytest.mark.parametrize("change", ["DELETE", "INSERT", "DELETE INSERT"])
@pytest.mark.parametrize("scope", ["", "WITH", "USING"])
def test_an_update_changes_only_the_graph_that_the_nested_group_names(
    tmp_path, scope, change, group, on_disk
):
    new = f"DELETE {{ {OLD} }}" if "DELETE" in change else ""
    new += f" INSERT {{ {NEW} }}" if "INSERT" in change else ""
    start = "WITH :other" if scope == "WITH" else ""
    using = "USING NAMED :g1 USING NAMED :g2" if scope == "USING" else ""
    default, one, two = ("a", "p", 1), ("b", "p", 2), ("c", "p", 3)
    for graph in ("zz", "g1"):
        dataset = filled(Dataset(store=Store(tmp_path / graph) if on_disk else Store()))
        where = f"{{ {OLD} {group.replace('NAME', ':' + graph)} }}"
        dataset.update(f"PREFIX : <urn:> {start} {new} {using} WHERE {where}")
        expected = {default, one, two}
        if graph == "g1":
            expected -= {one} if "DELETE" in change else set()
            expected |= {("b", "new", 2)} if "INSERT" in change else set()
        assert statements(dataset) == expected


@pytest.mark.parametrize("given", GIVEN)
@pytest.mark.parametrize(
    "where",
    [
        f"{OLD} {BOUND}",
        f"{OLD} {SELECTED}",
        OLD + " { BIND(NAME AS ?g) BIND(1 AS ?k) }",
        OLD + " { { BIND(NAME AS ?g) } UNION { BIND(:g2 AS ?g) } }",
        OLD + " FILTER EXISTS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " FILTER NOT EXISTS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " MINUS { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        OLD + " OPTIONAL { GRAPH ?g { ?s ?p ?z } { BIND(NAME AS ?g) } }",
        f"{BOUND} {OLD}",
    ],
)
def test_an_update_leaves_what_rdflib_leaves(where, given):
    for graph in (":g1", ":zz"):
        update = f"PREFIX : <urn:> DELETE {{ {OLD} }} WHERE {{ {where.replace('NAME', graph)} }}"
        dataset, reference = filled(Dataset()), filled(rdflib.graph.Dataset())
        dataset.update(update, initBindings=given)
        reference.update(update, initBindings=given)
        assert statements(dataset) == statements(reference), update


@pytest.mark.parametrize("given", [None, {"unused": Literal(1)}, {"s": URIRef("urn:b")}])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
def test_a_query_finds_the_rows_that_the_update_changes(group, given):
    # RDFLib's update does the same. Its query keeps the rows of every graph.
    dataset = filled(Dataset())
    where = f"SELECT ?g ?s {{ {OLD} {group} }}"
    assert rows(dataset, where.replace("NAME", "<urn:g1>"), given) == ["g=g1 s=b"]
    assert rows(dataset, where.replace("NAME", "<urn:zz>"), given) == []


@pytest.mark.parametrize("given", [{"g": URIRef("urn:g1")}, {"g": URIRef("urn:g2")}])
@pytest.mark.parametrize("group", [BOUND, SELECTED])
def test_a_query_with_a_given_value_that_bind_contradicts_answers_as_rdflib(group, given):
    # The standard has no initial values. An update changes nothing here, also as in RDFLib.
    for graph in ("<urn:g1>", "<urn:zz>"):
        query = f"SELECT ?g ?s {{ {OLD} {group.replace('NAME', graph)} }}"
        found = rows(filled(Dataset()), query, given)
        assert found == rows(filled(rdflib.graph.Dataset()), query, given)
        assert len(found) == 1


def test_an_update_compares_a_given_value_that_only_bind_uses():
    given = {"x": URIRef("urn:one")}
    for empty in (Dataset, rdflib.graph.Dataset):
        dataset = filled(empty())
        update = "INSERT { ?s ?p ?x } WHERE { { ?s ?p ?o } { BIND(<urn:two> AS ?x) } }"
        dataset.update(update, initBindings=given)
        assert statements(dataset) == {("a", "p", 1), ("b", "p", 2), ("c", "p", 3)}
        query = "SELECT ?s ?x { { ?s ?p ?o } { BIND(<urn:two> AS ?x) } }"
        assert rows(dataset, query, given) == ["s=a x=one"]


def test_a_missing_value_is_filled_in_and_terms_are_compared_exactly():
    dataset = Dataset()
    dataset.update('PREFIX : <urn:> INSERT DATA { :a :p 1 . :b :p "01"^^<urn:t> . :c :q 1 }')
    assert rows(
        dataset, "SELECT * { ?s <urn:p>|<urn:q> ?o OPTIONAL { ?s <urn:q> ?n } { BIND(1 AS ?n) } }"
    ) == [
        "n=1 o=01 s=b",
        "n=1 o=1 s=a",
        "n=1 o=1 s=c",
    ]
    assert rows(dataset, "SELECT * { ?s <urn:p> ?x { BIND(<urn:zz> AS ?s) } }") == []
    text = '"01"^^<http://www.w3.org/2001/XMLSchema#integer>'
    assert rows(dataset, f"SELECT * {{ ?s <urn:q> ?n {{ BIND({text} AS ?n) }} }}") == []


def test_an_error_after_such_a_row_is_raised():
    dataset = filled(Dataset())
    with pytest.raises(Exception, match=r"(?i)service"):
        rows(
            dataset,
            f"SELECT * {{ {OLD} {{ BIND(<urn:zz> AS ?g) SERVICE <urn:no> {{ ?x ?y ?z }} }} }}",
        )
