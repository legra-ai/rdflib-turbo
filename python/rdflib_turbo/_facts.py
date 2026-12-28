"""The facts of a graph with N3 formulas, for validation (ADR 0094)."""

from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import QuotedGraph
from rdflib.term import BNode, Variable

from ._formulas import holds_formulas
from .graph import Graph
from .graph import StoreDataset as Dataset


class Facts:
    """A native copy of a graph in which each formula and variable is a blank node.

    The statements inside a formula are no facts, so ``graph`` does not have them.
    """

    def __init__(self, source):
        self._source = source
        # bounded: one entry for each formula and variable that the source holds.
        self._names = {}
        policy = {"conformance": source.store.backend.conformance.requested}
        if isinstance(source, RDFLibDataset):
            self.graph = Dataset(default_union=source.default_union, **policy)
            default = source.default_graph.identifier
            for context in source.graphs():
                if isinstance(context, QuotedGraph):
                    continue
                name = context.identifier
                self._copy(
                    context,
                    self.graph.default_graph if name == default else self.graph.graph(name),
                )
        else:
            self.graph = Graph(identifier=source.identifier, **policy)
            self._copy(source, self.graph)
        for prefix, namespace in source.namespaces():
            self.graph.bind(prefix, namespace)
        self._terms = {name: term for term, name in self._names.items()}

    def name_of(self, term):
        """The term of the copy for a term of the source."""
        if isinstance(term, (QuotedGraph, Variable)):
            return self._names.setdefault(term, BNode())
        return term

    def _copy(self, source, target):
        target.addN((*map(self.name_of, triple), target) for triple in source)

    def write_back(self):
        """Add to the source what validation in place added to the copy."""
        terms = self._terms
        if not isinstance(self.graph, RDFLibDataset):
            pairs = [(self.graph, self._source)]
        else:
            pairs = [
                (
                    context,
                    self._source.default_graph
                    if context.identifier == self.graph.default_graph.identifier
                    else self._source.graph(context.identifier),
                )
                for context in self.graph.graphs()
            ]
        for context, target in pairs:
            for triple in context:
                triple = tuple(terms.get(term, term) for term in triple)
                if triple not in target:
                    target.add(triple)


def facts_of(graph):
    """`Facts` for a graph that RDFLib's Memory holds since its first formula, or None."""
    if isinstance(graph, (Graph, Dataset)) and holds_formulas(graph):
        return Facts(graph)
    return None
