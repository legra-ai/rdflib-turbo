"""Pickles and deep copies of graphs, compared with RDFLib's (ADR 0099)."""

import copy
import multiprocessing
import pickle
import random
import subprocess
import sys
from pathlib import Path

import pytest
import rdflib
from rdflib import RDF, XSD, BNode, Literal, URIRef
from rdflib.collection import Collection
from rdflib.namespace import NamespaceManager
from rdflib_turbo import Dataset, DirectionalLiteral, Graph, Store, TripleTerm

STORED = Path(__file__).parent / "fixtures" / "pickled_dataset_format_1.pickle"
S, P, OBJECT = (URIRef(f"urn:{name}") for name in "spo")
KINDS = {"graph": (rdflib.Graph, Graph), "dataset": (rdflib.Dataset, Dataset)}


def pickled(value, protocol=pickle.HIGHEST_PROTOCOL):
    return pickle.loads(pickle.dumps(value, protocol))


@pytest.fixture(params=[pickled, copy.deepcopy], ids=["pickle", "deepcopy"])
def again(request):
    return request.param


@pytest.fixture(params=KINDS)
def kinds(request):
    return KINDS[request.param]


def n3(graph):
    """The statements in full: `==` of literals does not see their spelling."""
    if isinstance(graph, rdflib.Dataset):
        return sorted(" ".join(getattr(t, "identifier", t).n3() for t in q) for q in graph.quads())
    return sorted(" ".join(term.n3() for term in row) for row in graph)


def prefixes(graph):
    return [(prefix, str(namespace)) for prefix, namespace in graph.namespaces()]


def filled(graph):
    graph.bind("zz", "http://z/")
    graph.bind("aa", "http://a/")
    target = graph.default_graph if isinstance(graph, rdflib.Dataset) else graph
    node = BNode("mine")
    target.add((URIRef("#relative"), RDF.type, node))
    target.add((node, P, Literal("x", lang="en-GB")))
    target.add((node, P, Literal("7", datatype=XSD.integer)))
    target.add((Literal("subject"), P, Literal("é\n")))
    if target is not graph:
        graph.graph(URIRef("urn:g")).add((S, P, OBJECT))
        graph.graph(BNode("name")).add((S, P, OBJECT))
        graph.graph(URIRef("urn:empty"))
    return graph


def test_statements_names_and_prefixes_come_back(kinds, again):
    found = []
    for kind in kinds:
        graph = filled(kind())
        result = again(graph)
        assert n3(result) == n3(graph)
        assert prefixes(result) == prefixes(graph)
        before = n3(graph)
        target = result.default_graph if isinstance(result, rdflib.Dataset) else result
        target.add((S, S, S))
        assert n3(graph) == before != n3(result)
        found.append((n3(again(graph)), prefixes(result), type(result) is type(graph)))
    assert found[0] == found[1]


@pytest.mark.parametrize("protocol", range(pickle.HIGHEST_PROTOCOL + 1))
def test_every_protocol_works(kinds, protocol):
    graph = filled(kinds[1]())
    assert n3(pickled(graph, protocol)) == n3(graph)


def test_settings_come_back(again):
    for kind in KINDS["graph"]:
        graph = kind(identifier="urn:me")
        result = again(graph)
        assert result.identifier == graph.identifier and result == graph
        assert hash(result) == hash(graph)
        assert again(kind()).identifier.startswith("N")
    for kind in KINDS["dataset"]:
        for union in (False, True):
            result = again(filled(kind(default_union=union)))
            assert result.default_union is union
            assert sorted(str(graph.identifier) for graph in result.graphs()) == [
                "name",
                "urn:empty",
                "urn:g",
                "urn:x-rdflib:default",
            ]


def test_the_base_and_the_spelling_of_literals_stay(again):
    """RDFLib loses both."""
    number = Literal("01", datatype=XSD.integer, normalize=False)
    graph = Graph(base="http://b/")
    graph.add((S, P, number))
    assert again(graph).base == "http://b/"
    assert n3(again(graph)) == [f"{S.n3()} {P.n3()} {number.n3()}"]
    dataset = Dataset(default_graph_base="http://b/")
    assert again(dataset).default_graph.base == "http://b/"
    assert again(rdflib.Graph(base="http://b/")).base is None


def test_rdf12_terms_come_back(again):
    graph = Graph()
    inner = TripleTerm(S, P, DirectionalLiteral("x", lang="ar", direction="rtl"))
    graph.add((S, P, TripleTerm(S, P, inner)))
    graph.add((S, P, DirectionalLiteral("x", lang="ar", direction="ltr")))
    assert n3(again(graph)) == n3(graph)


def spelled(source):
    """A literal that often differs from another one only in the capitals of its language tag."""
    text = source.choice("xy")
    tag = source.choice(["en", "EN", "En", "en-US", "en-us", "EN-US"])
    match source.randrange(4):
        case 0 | 1:
            return Literal(text, lang=tag)
        case 2:
            return DirectionalLiteral(text, lang=tag, direction=source.choice(["ltr", "rtl"]))
    return TripleTerm(S, P, spelled(source))


@pytest.mark.parametrize("kind", [Graph, Dataset])
def test_language_tags_that_differ_only_in_capitals_keep_them(kind, again):
    for seed in range(60):
        source = random.Random(seed)
        graph = kind()
        targets = [graph.default_graph, graph.graph(S)] if kind is Dataset else [graph]
        for _ in range(12):
            subject = URIRef(f"urn:{source.randrange(5)}")
            source.choice(targets).add((subject, P, spelled(source)))
        assert n3(again(graph)) == n3(graph)


def test_graphs_of_one_store_still_share_it(again):
    for kind in KINDS["dataset"]:
        dataset = filled(kind())
        named = dataset.graph(URIRef("urn:g"))
        first, second, whole, same = again([named, dataset.default_graph, dataset, dataset])
        assert first.store is second.store is whole.store
        assert whole is same
        first.add((OBJECT, OBJECT, OBJECT))
        assert len(whole.graph(URIRef("urn:g"))) == 2
        assert len(named) == 1
        # A named graph alone takes the whole store along.
        assert len(list(again(named).store.contexts())) == len(list(named.store.contexts()))
    alone = named.copy()
    assert len(list(again(alone).store.contexts())) == 1


@pytest.mark.parametrize("names", ["rdflib", "core", "none"])
def test_prefixes_that_were_not_used_yet_come_back(again, names):
    """The first use binds the initial set. A copy makes the same choice when it is used."""
    used = prefixes(Graph(bind_namespaces=names))
    for take in (again, lambda graph: graph.copy()):
        assert prefixes(take(Graph(bind_namespaces=names))) == used
        graph = Graph(bind_namespaces=names)
        graph.bind("zz", "http://z/")
        assert prefixes(take(graph)) == prefixes(graph)


def test_prefixes_of_a_dataset_that_were_not_used_yet_come_back(again):
    expected = prefixes(rdflib.Dataset())
    for take in (again, lambda dataset: dataset.copy(), Dataset.from_rdflib):
        assert prefixes(take(Dataset())) == expected
        assert prefixes(take(Dataset()).default_graph) == expected
    assert prefixes(Dataset.from_rdflib(Graph())) == expected
    dataset = Dataset()
    dataset.namespace_manager = NamespaceManager(dataset, "none")
    dataset.default_graph.namespace_manager = dataset.namespace_manager
    assert prefixes(again(dataset)) == []


def test_prefixes_in_another_graph_stay_there(again):
    for kind in KINDS["graph"]:
        other = kind(bind_namespaces="none")
        other.bind("zz", "http://z/")
        result = again(kind(namespace_manager=other.namespace_manager))
        assert prefixes(result) == prefixes(kind())


class Special(Graph):
    pass


class SpecialDataset(Dataset):
    pass


def test_subclasses_and_attributes_are_as_in_rdflib(again):
    graph = Special()
    graph.note = 1
    graph.add((S, P, OBJECT))
    result = again(graph)
    assert type(result) is Graph and len(result) == 1 and not hasattr(result, "note")
    assert type(again(SpecialDataset())) is SpecialDataset


def test_what_holds_a_graph_comes_back(again):
    for kind in KINDS["graph"]:
        graph = kind()
        head = BNode()
        items = again(Collection(graph, head, [Literal(1), Literal(2)]))
        assert list(items) == [Literal(1), Literal(2)] and items.graph is not graph
        resource = again(graph.resource(S))
        assert resource.identifier == S and len(resource.graph) == len(graph)
        assert len(again({"graph": graph})["graph"]) == len(graph)


def test_the_profile_and_the_storage_api_come_back(again):
    graph = Graph(conformance="current")
    assert again(graph).conformance.requested == "current"
    store = Store()
    store.update("INSERT DATA { <urn:s> <urn:p> <urn:o> }")
    store.infer(inference="rdfs")
    result = again(store)
    assert len(result) == len(store) and result._last_inference is None
    result.update("DELETE WHERE { ?s ?p ?o }")
    assert len(store) and not len(result)


def test_a_shallow_copy_shares_the_storage():
    for value in (Store(), Graph(), Dataset()):
        result = copy.copy(value)
        store, shared = (getattr(getattr(v, "store", v), "backend", v) for v in (value, result))
        store.update("INSERT DATA { <urn:s> <urn:p> <urn:o> }")
        assert len(shared) == 1


def test_a_graph_after_inference_or_with_formulas_comes_back(again):
    graph = Graph()
    graph.parse(data="<urn:s> a <urn:C> .", format="turtle")
    graph.infer(inference="rdfs")
    assert n3(again(graph)) == n3(graph)
    graph.parse(data="{ <urn:s> <urn:p> ?x } <urn:p> <urn:o> .", format="n3")
    result = again(graph)
    assert type(result) is Graph and len(result) == len(graph)


def test_an_open_transaction_is_refused(kinds):
    graph = Graph()
    with graph.transaction() as transaction:
        transaction.add((S, P, OBJECT))
        for take in (pickle.dumps, copy.deepcopy):
            with pytest.raises(TypeError, match=r"inside a transaction .* commit first"):
                take(transaction)
        assert len(transaction.copy()) == 1
        # The graph outside has what was committed.
        assert len(pickled(graph)) == 0
    assert len(pickled(graph)) == 1


def test_a_store_on_disk_is_refused(tmp_path):
    with Store(tmp_path / "database") as store:
        graph = Graph(store)
        graph.add((S, P, OBJECT))
        for take in (pickle.dumps, copy.deepcopy):
            for value in (graph, store):
                with pytest.raises(TypeError, match=r"store on disk .* send its path"):
                    take(value)
        assert n3(pickled(graph.copy())) == n3(graph)
        assert len(copy.copy(store)) == 1


def test_a_closed_store_is_an_error(again):
    store = Store()
    store.close()
    with pytest.raises(RuntimeError, match="closed"):
        again(store)


def test_a_damaged_pickle_is_an_error():
    native = filled(Dataset()).store.backend._native
    data = native.pickled()
    for changed in (b"", data[:-1], data[:40], data[:50] + b"?" + data[51:], data + b"?"):
        with pytest.raises(ValueError, match="cut or damaged"):
            type(native).from_pickled(changed)
    with pytest.raises(ValueError, match=r"format 2, .* format 1.* N-Quads"):
        type(native).from_pickled(data[:8] + b"\2" + data[9:])


def stored_dataset():
    """The content of the stored pickle. To make it: ``python tests/test_pickling.py``."""
    dataset = Dataset(default_union=True, default_graph_base="http://b/")
    filled(dataset)
    dataset.add((S, P, Literal("01", datatype=XSD.integer, normalize=False), URIRef("urn:g")))
    dataset.add((S, P, TripleTerm(S, P, DirectionalLiteral("x", lang="ar", direction="rtl"))))
    return dataset


def test_a_pickle_of_an_earlier_version_is_read():
    """If this fails, the form changed: it then needs a new number (ADR 0099), and a new file."""
    found = pickle.loads(STORED.read_bytes())
    expected = stored_dataset()
    assert n3(found) == n3(expected) and prefixes(found) == prefixes(expected)
    assert (found.default_union, found.default_graph.base) == (True, "http://b/")
    assert {str(graph.identifier) for graph in found.graphs()} >= {"urn:empty", "name"}


PROCESSES = """
import multiprocessing, sys
from concurrent.futures import ProcessPoolExecutor
from rdflib import URIRef
from rdflib_turbo import Graph

ROW = (URIRef("urn:o"), URIRef("urn:p"), URIRef("urn:s"))

def enlarged(graph):
    graph.add(ROW)
    return len(graph), graph

if __name__ == "__main__":
    graph = Graph().parse(data="<urn:s> <urn:p> 1, [] .", format="turtle")
    context = multiprocessing.get_context(sys.argv[1])
    with ProcessPoolExecutor(1, mp_context=context) as pool:
        count, result = pool.submit(enlarged, graph).result(timeout=120)
    assert count == len(result) == 3 and len(graph) == 2
    assert ROW in result and ROW not in graph
"""


@pytest.mark.parametrize("method", multiprocessing.get_all_start_methods())
def test_graphs_go_to_other_processes_and_back(method, tmp_path):
    program = tmp_path / "program.py"
    program.write_text(PROCESSES)
    done = subprocess.run(
        [sys.executable, "-P", str(program), method],
        capture_output=True,
        text=True,
        timeout=240,
        check=False,
    )
    assert done.returncode == 0, done.stderr


if __name__ == "__main__":
    STORED.write_bytes(pickle.dumps(stored_dataset(), 4))
