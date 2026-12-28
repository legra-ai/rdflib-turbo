"""Updates on a Dataset whose default graph is the union of all graphs."""

import pytest
from rdflib import Dataset as RDFLibDataset
from rdflib import Literal, URIRef
from rdflib_turbo import Dataset, Store, StoreDataset

# One statement is in all three graphs.
QUADS = """
<urn:a> <urn:p> 0 . <urn:s> <urn:p> 7 .
<urn:g> { <urn:b> <urn:p> 1 . <urn:s> <urn:p> 7 }
<urn:h> { <urn:c> <urn:p> 2 . <urn:s> <urn:p> 7 }
"""
FOUND = "{ ?s <urn:p> ?o }"
IN_GRAPH = "{ GRAPH ?g { ?s <urn:p> ?o } }"
UPDATES = [
    f"INSERT {{ ?s <urn:q> ?o }} WHERE {FOUND}",
    f"DELETE {{ ?s <urn:p> ?o }} WHERE {FOUND}",
    f"DELETE {{ ?s <urn:p> ?o }} INSERT {{ ?s <urn:q> ?o }} WHERE {FOUND}",
    f"DELETE {{ GRAPH <urn:g> {{ ?s <urn:p> ?o }} }} WHERE {FOUND}",
    f"INSERT {{ GRAPH <urn:new> {{ ?s <urn:q> ?o }} }} WHERE {FOUND}",
    f"INSERT {{ GRAPH ?g {{ ?s <urn:q> ?o }} }} WHERE {IN_GRAPH}",
    "INSERT { GRAPH ?g { ?s <urn:q> ?o } } WHERE { ?s <urn:p> ?o . GRAPH ?g { ?s <urn:p> ?o } }",
    # A statement in several graphs is one solution.
    "INSERT { <urn:n> <urn:n> ?n } WHERE { SELECT (COUNT(*) AS ?n) { ?s ?p ?o } }",
    f"WITH <urn:g> INSERT {{ ?s <urn:q> ?o }} WHERE {FOUND}",
    f"WITH <urn:g> DELETE {{ ?s <urn:p> ?o }} WHERE {FOUND}",
    f"INSERT {{ ?s <urn:q> ?o }} WHERE {FOUND} ; DELETE {{ ?s <urn:q> 1 }} WHERE {{ ?s <urn:p> 1 }}",
]

# The patterns of DELETE WHERE.
DELETED = [
    FOUND,
    IN_GRAPH,
    "{ ?s ?p ?o }",
    "{ ?s <urn:p> 7 }",
    "{ ?s <urn:p> 1 }",
    "{ ?s <urn:p> ?o . ?t <urn:p> ?o }",
    "{ GRAPH <urn:g> { ?s <urn:p> ?o } }",
    "{ ?s <urn:p> ?o . GRAPH <urn:g> { ?s <urn:p> ?o } }",
    "{ ?s <urn:p> ?o . GRAPH ?g { ?s <urn:p> ?o } }",
    "{ GRAPH ?g { ?s <urn:p> ?o } GRAPH ?h { ?s <urn:p> ?o } }",
]


def filled(dataset):
    return dataset.parse(data=QUADS, format="trig")


def quads(dataset):
    return sorted(
        tuple(str(getattr(term, "identifier", term)) for term in quad) for quad in dataset.quads()
    )


def expected(update, bindings=None):
    reference = filled(RDFLibDataset(default_union=True))
    reference.update(update, initBindings=bindings)
    return quads(reference)


@pytest.mark.parametrize("update", UPDATES)
def test_the_where_of_an_update_searches_all_graphs(update):
    dataset = filled(Dataset(default_union=True))
    dataset.update(update)
    assert quads(dataset) == expected(update)


@pytest.mark.parametrize("update", UPDATES)
def test_in_a_transaction_and_in_a_store_on_disk(tmp_path, update):
    with Store(tmp_path / "store") as store:
        dataset = filled(StoreDataset(store=store, default_union=True))
        before = quads(dataset)
        with pytest.raises(LookupError), dataset.transaction() as pending:
            pending.update(update)
            assert quads(pending) == expected(update)
            raise LookupError
        assert quads(dataset) == before
        with dataset.transaction() as pending:
            pending.update(update)
        assert quads(dataset) == expected(update)
    with Store(tmp_path / "store") as store:
        assert quads(StoreDataset(store=store)) == expected(update)


@pytest.mark.parametrize("default_union", [False, True])
@pytest.mark.parametrize("pattern", DELETED)
def test_delete_where_is_short_for_delete_with_a_where(pattern, default_union):
    written_out = f"DELETE {pattern} WHERE {pattern}"
    dataset = filled(Dataset(default_union=default_union))
    dataset.update(f"DELETE WHERE {pattern}")
    other = filled(Dataset(default_union=default_union))
    other.update(written_out)
    reference = filled(RDFLibDataset(default_union=default_union))
    reference.update(written_out)
    assert quads(dataset) == quads(other) == quads(reference)


@pytest.mark.parametrize("default_union", [False, True])
def test_deletions_without_graph_keep_the_named_graphs(default_union):
    # RDFLib deletes from the named graphs too, which SPARQL does not say.
    deletions = (
        "DELETE WHERE { ?s <urn:p> 7 }",
        "DELETE DATA { <urn:s> <urn:p> 7 }",
        "CLEAR DEFAULT",
        "MOVE DEFAULT TO <urn:new>",
    )
    for update in deletions:
        dataset = filled(Dataset(default_union=default_union))
        before = quads(dataset)
        dataset.update(update)
        gone = [quad for quad in before if quad not in quads(dataset)]
        assert gone
        assert not [quad for quad in gone if quad[3] in ("urn:g", "urn:h")]


@pytest.mark.parametrize("default_union", [False, True])
@pytest.mark.parametrize("verb", ["ADD", "COPY", "MOVE"])
def test_copies_of_the_default_graph_have_only_its_statements(verb, default_union):
    # RDFLib raises ValueError, after it has emptied the target for COPY and MOVE.
    dataset = filled(Dataset(default_union=default_union))
    expected = set(dataset.default_graph)
    dataset.update(f"{verb} DEFAULT TO <urn:new>")
    assert set(dataset.graph(URIRef("urn:new"))) == expected
    assert set(dataset.default_graph) == (set() if verb == "MOVE" else expected)


@pytest.mark.parametrize("default_union", [False, True])
def test_a_statement_is_deleted_everywhere_with_graph(default_union):
    dataset = filled(Dataset(default_union=default_union))
    pattern = "{ ?s <urn:p> 7 }"
    dataset.update(
        f"DELETE {{ GRAPH ?g {pattern} }} WHERE {{ GRAPH ?g {pattern} }} ; DELETE WHERE {pattern}"
    )
    assert quads(dataset) == [quad for quad in quads(filled(Dataset())) if quad[0] != "urn:s"]


def test_an_update_finds_what_the_transaction_added():
    dataset = Dataset(default_union=True)
    with dataset.transaction() as pending:
        pending.graph(URIRef("urn:g")).add((URIRef("urn:s"), URIRef("urn:p"), Literal(1)))
        pending.update("DELETE { GRAPH <urn:g> { ?s <urn:p> ?o } } WHERE { ?s <urn:p> ?o }")
    assert not list(dataset.quads())


def test_initial_bindings():
    bindings = {"s": URIRef("urn:b")}
    for update in UPDATES[0], UPDATES[3]:
        dataset = filled(Dataset(default_union=True))
        dataset.update(update, initBindings=bindings)
        assert quads(dataset) == expected(update, bindings)


def test_without_default_union_it_searches_the_default_graph():
    for update in UPDATES[0], "DELETE WHERE { ?s <urn:p> ?o }":
        dataset = filled(Dataset())
        dataset.update(update)
        named = [quad for quad in quads(filled(Dataset())) if quad[3] in ("urn:g", "urn:h")]
        assert [quad for quad in quads(dataset) if quad[3] in ("urn:g", "urn:h")] == named
        assert not {quad[0] for quad in quads(dataset) if quad not in named} & {"urn:b", "urn:c"}


@pytest.mark.parametrize(
    "graphs", ["USING <urn:g>", "USING <urn:g> USING <urn:h>", "USING NAMED <urn:g>"]
)
@pytest.mark.parametrize("pattern", [FOUND, IN_GRAPH])
def test_using_selects_its_graphs_with_and_without_default_union(graphs, pattern):
    # RDFLib tries to load these graphs from the web, and raises.
    update = f"INSERT {{ ?s <urn:q> ?o }} {graphs} WHERE {pattern}"
    plain, union = filled(Dataset()), filled(Dataset(default_union=True))
    plain.update(update)
    union.update(update)
    assert quads(union) == quads(plain)
    assert (len(quads(union)) > 6) == ((pattern == IN_GRAPH) == ("NAMED" in graphs))


def test_a_graph_of_the_dataset_keeps_to_itself():
    dataset = filled(Dataset(default_union=True))
    dataset.graph(URIRef("urn:g")).update("DELETE WHERE { ?s <urn:p> ?o }")
    assert quads(dataset) == [quad for quad in quads(filled(Dataset())) if quad[3] != "urn:g"]


def test_a_change_of_default_union_counts_at_once():
    dataset = filled(Dataset())
    dataset.default_union = True
    dataset.update(UPDATES[0])
    assert quads(dataset) == expected(UPDATES[0])
