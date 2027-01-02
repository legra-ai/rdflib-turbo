"""``rdflib.compare`` for rdflib-turbo's own graphs (ADR 0081).

RDFLib's functions compare the text of terms, so to them ``"x"@en-GB`` and
``"x"@en-gb`` are different, although the terms are equal. When one of the
compared graphs is ours, both are read with their tags in lower case. Graphs
that RDFLib returns keep the tags as written. A comparison of graphs that are
all RDFLib's own runs RDFLib's code unchanged.
"""

from __future__ import annotations

from collections.abc import Iterator
from functools import wraps
from types import ModuleType

from rdflib.graph import Graph as RDFLibGraph
from rdflib.graph import ReadOnlyGraphAggregate
from rdflib.term import BNode, Literal, Node, URIRef

from ._loading import load
from ._rdf12 import DirectionalLiteral, TripleTerm

# bounded: the two types of terms without a language tag.
UNTAGGED = frozenset({URIRef, BNode})

MARK = "_rdflib_turbo_source"
"""Set on the ``IsomorphicGraph`` that ``to_isomorphic`` makes of our own graph."""


def _lower(term: Node) -> Node:
    """The equal term whose language tags are in lower case."""
    if isinstance(term, TripleTerm):
        return TripleTerm(_lower(term.subject), term.predicate, _lower(term.object))
    if not isinstance(term, Literal) or not term.language or term.language.islower():
        return term
    language = term.language.lower()
    if isinstance(term, DirectionalLiteral):
        return DirectionalLiteral(str(term), language, term.direction)
    return Literal(str(term), lang=language)


class _Row(tuple):
    """A statement with its tags in lower case, and the statement as written."""

    written: tuple[Node, ...]

    @classmethod
    def of(cls, statement: tuple[Node, ...]) -> _Row:
        row = cls(_lower(term) for term in statement)
        row.written = statement
        return row


class TagsInLowerCase:
    """What RDFLib's comparison reads of a graph, with every tag in lower case."""

    def __init__(self, graph: RDFLibGraph) -> None:
        self.graph = graph
        # RDFLib asks this for each pair of nodes, so it goes to the graph directly. It also
        # takes a set of triples, which has none: only blank nodes need it.
        if hasattr(graph, "triples"):
            self.triples = graph.triples

    def __iter__(self) -> Iterator[tuple[Node, ...]]:
        # Graphs without capitals must not get slower: their statements pass as they are.
        for statement in self.graph:
            value = statement[2]
            kind = type(value)
            if type(statement[0]) in UNTAGGED and (
                kind in UNTAGGED
                or (kind is Literal and ((tag := value.language) is None or tag.islower()))
            ):
                yield statement
            else:
                yield _Row.of(statement)

    def __len__(self) -> int:
        return len(self.graph)


def _ours(graph: object) -> bool:
    load("rdflib_turbo.graph")
    from .graph import Graph, RDFLibStore, StoreDataset

    if isinstance(graph, (TagsInLowerCase, Graph, StoreDataset)) or hasattr(graph, MARK):
        return True
    if isinstance(graph, ReadOnlyGraphAggregate):
        return any(_ours(member) for member in graph.graphs)
    return isinstance(getattr(graph, "store", None), RDFLibStore)


def comparable(*graphs: RDFLibGraph) -> tuple[RDFLibGraph | TagsInLowerCase, ...]:
    """The graphs as they are, or all with tags in lower case if one of them is ours."""
    if not any(_ours(graph) for graph in graphs):
        return graphs
    return tuple(
        graph if isinstance(graph, TagsInLowerCase) else TagsInLowerCase(graph) for graph in graphs
    )


def apply(module: ModuleType) -> None:
    """Let an executed ``rdflib.compare`` ignore the case of tags in our own graphs."""
    isomorphic, similar = module.isomorphic, module.similar
    graph_diff, to_isomorphic = module.graph_diff, module.to_isomorphic
    to_canonical_graph = module.to_canonical_graph
    isomorphic_graph, canonicalizer = module.IsomorphicGraph, module._TripleCanonicalizer
    internal_hash, equals = isomorphic_graph.internal_hash, isomorphic_graph.__eq__

    class WrittenTriples(canonicalizer):
        """Labels from the tags in lower case, in triples with the tags as written."""

        def _canonicalize_bnodes(self, triple, labels):
            return super()._canonicalize_bnodes(getattr(triple, "written", triple), labels)

    @wraps(isomorphic)
    def turbo_isomorphic(graph1, graph2):
        return isomorphic(*comparable(graph1, graph2))

    @wraps(similar)
    def turbo_similar(g1, g2):
        return similar(*comparable(g1, g2))

    @wraps(graph_diff)
    def turbo_graph_diff(g1, g2):
        # RDFLib's function calls the module's to_canonical_graph, which is ours below.
        return graph_diff(*comparable(g1, g2))

    @wraps(to_canonical_graph)
    def turbo_to_canonical_graph(g1, stats=None):
        (source,) = comparable(g1)
        if source is g1 and not isinstance(g1, TagsInLowerCase):
            return to_canonical_graph(g1, stats=stats)
        graph = RDFLibGraph()
        graph += WrittenTriples(source).canonical_triples(stats=stats)
        return ReadOnlyGraphAggregate([graph])

    @wraps(to_isomorphic)
    def turbo_to_isomorphic(graph):
        result = to_isomorphic(graph)
        if _ours(graph):
            setattr(result, MARK, True)
        return result

    @wraps(internal_hash)
    def turbo_internal_hash(self, stats=None):
        (source,) = comparable(self)
        if source is self:
            return internal_hash(self, stats=stats)
        return canonicalizer(source).to_hash(stats=stats)

    @wraps(equals)
    def turbo_equals(self, other):
        if isinstance(other, isomorphic_graph) and (_ours(self) or _ours(other)):
            return len(self) == len(other) and turbo_isomorphic(self, other)
        return equals(self, other)

    module.isomorphic = turbo_isomorphic
    module.similar = turbo_similar
    module.graph_diff = turbo_graph_diff
    module.to_canonical_graph = turbo_to_canonical_graph
    module.to_isomorphic = turbo_to_isomorphic
    isomorphic_graph.internal_hash = turbo_internal_hash
    isomorphic_graph.__eq__ = turbo_equals
