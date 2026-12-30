"""``rdflib.compare`` ignores the case of language tags in our own graphs (ADR 0081)."""

import importlib.machinery
import importlib.util
import inspect
import os
import random
import subprocess
import sys
from pathlib import Path

import pytest
import rdflib.compare as reference
from rdflib import BNode, Literal, URIRef
from rdflib.graph import Graph as RDFLibGraph
from rdflib.graph import ReadOnlyGraphAggregate
from rdflib_turbo import DirectionalLiteral, Graph, TripleTerm, _compare
from rdflib_turbo import compare as native

P, Q = URIRef("urn:p"), URIRef("urn:q")
TAGS = ("EN-GB", "de", "en-GB", "en-ab", "en-gb")
REPEATS = 200
GRAPHS = 60
EITHER_IS_OURS = [(Graph, Graph), (Graph, RDFLibGraph), (RDFLibGraph, Graph)]


def overlaid():
    """A copy of ``rdflib.compare`` with the overlay; the imported module stays RDFLib's."""
    spec = importlib.machinery.PathFinder.find_spec(
        "rdflib.compare", sys.modules["rdflib"].__path__
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    _compare.apply(module)
    return module


compare = overlaid()


def no_difference(one, other):
    _, first, second = compare.graph_diff(one, other)
    return not len(first) and not len(second)


CHECKS = {
    "isomorphic": compare.isomorphic,
    "to_isomorphic": lambda one, other: compare.to_isomorphic(one) == compare.to_isomorphic(other),
    "not different": lambda one, other: (
        not compare.to_isomorphic(one) != compare.to_isomorphic(other)
    ),
    "graph_diff": no_difference,
    "similar": compare.similar,
}
checks = pytest.mark.parametrize("check", CHECKS.values(), ids=CHECKS)


def built(factory, statements, fold=False):
    """A graph of the statements with new blank nodes, which are numbers here."""
    nodes, graph = {}, factory()
    for subject, predicate, value in statements:
        if isinstance(value, int):
            value = nodes.setdefault(value, BNode())
        else:
            value = Literal(value[0], lang=value[1].lower() if fold else value[1])
        graph.add((nodes.setdefault(subject, BNode()), predicate, value))
    return graph


PAIR = [(0, P, 1), (1, P, 0), (0, Q, ("x", "en-GB")), (1, Q, ("x", "en-gb"))]


def statements(seed):
    """Random statements; of equal ones only the first, so that each has one spelling."""
    chosen, result = random.Random(seed), {}
    for _ in range(9):
        subject, predicate = chosen.randrange(5), chosen.choice((P, Q))
        if chosen.random() < 0.5:
            value = key = chosen.randrange(5)
        else:
            value = (chosen.choice("xy"), chosen.choice(TAGS))
            key = (value[0], value[1].lower())
        result.setdefault((subject, predicate, key), (subject, predicate, value))
    return list(result.values())


@checks
@pytest.mark.parametrize(("left", "right"), EITHER_IS_OURS)
def test_an_exact_copy_is_the_same(check, left, right):
    assert all(check(built(left, PAIR), built(right, PAIR)) for _ in range(REPEATS))


@checks
@pytest.mark.parametrize(("left", "right"), EITHER_IS_OURS)
@pytest.mark.parametrize("fold", [False, True], ids=["copy", "lower case"])
def test_random_graphs_are_the_same_as_their_copies(check, left, right, fold):
    for seed in range(GRAPHS):
        rows = statements(seed)
        shuffled = random.Random(-seed - 1).sample(rows, len(rows))
        assert check(built(left, rows), built(right, shuffled, fold)), (seed, rows)


def test_other_graphs_stay_different():
    for seed in range(GRAPHS):
        rows = statements(seed)
        changed = [*rows[:-1], (rows[-1][0], rows[-1][1], ("z", "en-GB"))]
        one, other = built(Graph, rows), built(Graph, changed)
        assert not compare.isomorphic(one, other)
        assert compare.to_isomorphic(one) != compare.to_isomorphic(other)
        assert not no_difference(one, other)
        assert native.isomorphic(one, other) is False
    assert compare.to_isomorphic(one) != one


def spelled(graph):
    return sorted(" ".join(term.n3() for term in row) for row in graph)


def test_the_graphs_returned_keep_the_tags_as_written():
    lower, written = built(Graph, PAIR, fold=True), built(Graph, PAIR)
    canonical = compare.to_canonical_graph(written)
    assert type(canonical) is ReadOnlyGraphAggregate
    tags = [str(value.language) for value in canonical.objects(None, Q)]
    assert set(canonical) == set(compare.to_canonical_graph(lower))

    capital = Graph().add((BNode(), Q, Literal("x", lang="en-GB")))
    small = Graph().add((BNode(), Q, Literal("x", lang="en-gb")))
    for left, right in ((capital, small), (capital, capital)):
        (row,) = compare.to_canonical_graph(left)
        assert row[2].language == "en-GB"
        both, first, second = compare.graph_diff(left, right)
        assert (len(both), len(first), len(second)) == (1, 0, 0)
    _, first, _ = compare.graph_diff(capital, Graph())
    _, _, second = compare.graph_diff(RDFLibGraph(), capital)
    assert [str(o.language) for g in (first, second) for o in g.objects()] == ["en-GB"] * 2
    assert spelled(compare.to_isomorphic(capital)) == spelled(capital)
    # RDFLib's store has one spelling of equal literals for a search by predicate.
    assert len(tags) == 2


def test_the_canonical_graph_has_the_spelling_of_each_statement():
    for seed in range(GRAPHS):
        graph = built(Graph, statements(seed))
        canonical = sorted(
            (p, o.n3()) for _, p, o in compare.to_canonical_graph(graph) if isinstance(o, Literal)
        )
        assert canonical == sorted((p, o.n3()) for _, p, o in graph if isinstance(o, Literal))


def test_graphs_of_rdflib_alone_are_untouched():
    for seed in range(GRAPHS):
        one = built(RDFLibGraph, statements(seed))
        other = RDFLibGraph()
        for row in one:
            other.add(row)
        ours, theirs = {}, {}
        assert set(compare.to_canonical_graph(one, ours)) == set(
            reference.to_canonical_graph(one, theirs)
        )
        assert set(ours) == set(theirs)
        assert ours["triple_count"] == theirs["triple_count"]
        assert spelled(compare.to_canonical_graph(one)) == spelled(
            reference.to_canonical_graph(one)
        )
        digest = compare.to_isomorphic(one).graph_digest()
        assert digest == reference.to_isomorphic(one).graph_digest()
        assert compare.isomorphic(one, other) is reference.isomorphic(one, other)
    capital = RDFLibGraph().add((P, Q, Literal("x", lang="en-GB")))
    small = RDFLibGraph().add((P, Q, Literal("x", lang="en-gb")))
    assert not compare.isomorphic(capital, small)
    assert compare.to_isomorphic(capital) != compare.to_isomorphic(small)


def test_labels_and_hashes_of_tags_in_lower_case_are_those_of_rdflib():
    for seed in range(GRAPHS):
        rows = statements(seed)
        ours, theirs = built(Graph, rows), built(RDFLibGraph, rows, fold=True)
        assert set(compare.to_canonical_graph(ours)) == set(reference.to_canonical_graph(theirs))
        stats, expected = {}, {}
        digest = compare.to_isomorphic(ours).internal_hash(stats=stats)
        assert digest == reference.to_isomorphic(theirs).internal_hash(stats=expected)
        assert stats["graph_digest"] == expected["graph_digest"]
        assert set(stats) == set(expected)


def test_the_module_keeps_its_names_signatures_and_types():
    assert compare.__all__ == reference.__all__
    for name in compare.__all__:
        ours, theirs = getattr(compare, name), getattr(reference, name)
        assert (ours.__name__, ours.__doc__) == (theirs.__name__, theirs.__doc__)
        assert inspect.signature(ours) == inspect.signature(theirs)
    graph = built(Graph, PAIR)
    isomorphic = compare.to_isomorphic(graph)
    assert type(isomorphic) is compare.IsomorphicGraph
    assert isomorphic.identifier == graph.identifier
    assert compare.to_isomorphic(isomorphic) is isomorphic
    assert isinstance(hash(isomorphic), int)
    assert compare.isomorphic(graph1=graph, graph2=graph)
    assert [type(part) for part in compare.graph_diff(g1=graph, g2=graph)] == [
        type(part) for part in reference.graph_diff(graph, graph)
    ]
    assert compare.similar(g1=graph, g2=graph)


def test_views_of_our_graphs_count_as_ours():
    graph = built(Graph, PAIR)
    canonical = native.to_canonical_graph(graph)
    assert compare.isomorphic(canonical, built(RDFLibGraph, PAIR, fold=True))
    over_our_store = RDFLibGraph(store=graph.store, identifier=graph.identifier)
    assert compare.isomorphic(over_our_store, built(RDFLibGraph, PAIR, fold=True))


GROUND = [
    (URIRef("urn:a"), P, URIRef("urn:b")),
    (URIRef("urn:a"), Q, Literal("x", lang="en-gb")),
    (URIRef("urn:b"), Q, Literal(1)),
]


@pytest.mark.parametrize("collect", [set, list, iter], ids=["set", "list", "generator"])
@pytest.mark.parametrize("name", ["similar", "isomorphic", "graph_diff"])
@pytest.mark.parametrize("swapped", [False, True])
@pytest.mark.parametrize("triples", [GROUND, GROUND[:2], []], ids=["same", "fewer", "none"])
def test_other_collections_of_triples_compare_as_in_rdflib(collect, name, swapped, triples):
    def answer(module, factory):
        graph = factory()
        for triple in GROUND:
            graph.add(triple)
        pair = (graph, collect(triples))
        result = getattr(module, name)(*(reversed(pair) if swapped else pair))
        return result if isinstance(result, bool) else [set(part) for part in result]

    assert answer(compare, Graph) == answer(reference, RDFLibGraph)


def test_other_collections_are_read_with_tags_in_lower_case():
    graph = Graph()
    for triple in GROUND:
        graph.add(triple)
    capitals = {
        (s, p, Literal(str(o), lang="en-GB") if o.n3().endswith("gb") else o) for s, p, o in GROUND
    }
    assert compare.similar(graph, capitals) and compare.isomorphic(capitals, graph)


def test_blank_nodes_need_a_graph_as_in_rdflib():
    for module, factory in ((compare, Graph), (reference, RDFLibGraph)):
        graph = built(factory, PAIR)
        with pytest.raises(AttributeError, match="triples"):
            module.isomorphic(graph, set(graph))
        assert module.similar(graph, set(graph))


@pytest.mark.parametrize("factory", [Graph, RDFLibGraph])
def test_rdf12_terms_compare_their_tags_without_case(factory):
    def graph(tag):
        node, text = BNode(), Literal("x", lang=tag)
        result = Graph() if tag == "en-GB" else factory()
        result.add((node, P, TripleTerm(P, Q, text)))
        result.add((node, Q, TripleTerm(P, Q, TripleTerm(P, Q, text))))
        return result.add((node, Q, DirectionalLiteral("x", tag, "rtl")))

    assert compare.isomorphic(graph("en-GB"), graph("en-gb"))
    assert no_difference(graph("en-GB"), graph("en-gb"))
    assert spelled(compare.to_canonical_graph(graph("en-GB")))[0].count("en-GB") == 1


def test_equal_triple_terms_have_one_hash_and_keep_their_text():
    capital, small = (TripleTerm(P, Q, Literal("x", lang=tag)) for tag in ("en-GB", "en-gb"))
    assert capital == small and not capital != small and hash(capital) == hash(small)
    assert str(capital) != str(small)
    assert capital != TripleTerm(P, Q, Literal("y", lang="en-GB"))
    assert capital != URIRef(str(capital)) and URIRef(str(capital)) != capital


@pytest.mark.parametrize(
    ("alias", "first"),
    [
        ("1", "import rdflib.compare"),
        ("1", "import rdflib_turbo.compare"),
        ("1", "from rdflib.compare import isomorphic"),
        ("0", "import rdflib.compare"),
    ],
)
def test_the_alias_decides(alias, first):
    root = Path(__file__).resolve().parents[1]
    code = f"""
{first}
import rdflib.compare, rdflib_turbo, rdflib_turbo.compare
def graph(tag):
    return rdflib_turbo.Graph().parse(data='<urn:s> <urn:p> "x"@' + tag + ' .', format="nt")
same = rdflib.compare.isomorphic(graph("en-GB"), graph("en-gb"))
print(same, rdflib_turbo.compare.similar is rdflib.compare.similar)
"""
    env = {k: v for k, v in os.environ.items() if k not in ("RDFLIB_TURBO_ALIAS", "TURBO_ALIAS")}
    env["RDFLIB_TURBO_ALIAS"] = alias
    completed = subprocess.run(
        [sys.executable, "-c", (root / "python/rdflib_turbo_alias.pth").read_text() + code],
        capture_output=True,
        text=True,
        env=env,
        timeout=120,
        check=False,
    )
    assert completed.stdout.split() == [str(alias == "1"), "True"], completed.stderr
