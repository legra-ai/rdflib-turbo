"""Pickling and deep copies of graphs (ADR 0099).

A pickle names the two functions below, and people keep pickles: their names, their
arguments and the states of the stores stay readable for later versions.
"""

from rdflib.graph import Graph as RDFLibGraph

from ._loading import load

_MANAGER = "_Graph__namespace_manager"


def initial_names(graph):
    """The set of prefixes that `graph` binds on its first use, or "none" if that is over.

    RDFLib's manager binds it on the store when a caller first asks for it.
    """
    manager = graph.__dict__[_MANAGER]
    # Prefixes in the store of another graph do not travel.
    if manager is None or manager.store is not graph.store:
        return graph._bind_namespaces
    return "none"


def restore_graph(store, identifier, base, names):
    load("rdflib_turbo.graph")
    from .graph import Graph

    graph = Graph.__new__(Graph)
    # The state of the store can come later: with formulas, its Memory refers to its graphs.
    RDFLibGraph.__init__(graph, store, identifier, base=base, bind_namespaces=names)
    return graph


def dataset_settings(dataset):
    """What `restore_dataset` needs besides the class and the store."""
    default = dataset.default_graph
    names = initial_names(dataset), initial_names(default)
    return dataset.default_union, default.identifier, default.base, *names


def restore_dataset(kind, store, default_union, identifier, base, names, default_names):
    dataset = kind(store, default_union)
    dataset._bind_namespaces = names
    # A program can put one of its named graphs in the place of the default graph.
    dataset.default_graph = restore_graph(dataset.store, identifier, base, default_names)
    return dataset


class PickledGraph:
    """A graph as its store, its name and its base. Subclasses come back as `Graph`, as in RDFLib."""

    def __reduce__(self):
        return restore_graph, (self.store, self.identifier, self.base, initial_names(self))


class PickledDataset:
    """A dataset as its store and settings. RDFLib keeps the class too, and calls it like this."""

    def __reduce__(self):
        return restore_dataset, (type(self), self.store, *dataset_settings(self))
