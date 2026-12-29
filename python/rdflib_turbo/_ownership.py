"""Native graph ownership operations, independent from RDFLib RDF transport."""

from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph

from .store import Store


class GraphOwnership:
    @property
    def namespace_manager(self):
        """RDFLib's manager. The first read binds its initial set, also for other threads."""
        manager = self.__dict__["_Graph__namespace_manager"]
        if manager is None:
            with self.store._namespaces.initializing():
                manager = RDFLibGraph.namespace_manager.fget(self)
        return manager

    @namespace_manager.setter
    def namespace_manager(self, manager):
        RDFLibGraph.namespace_manager.fset(self, manager)

    @property
    def conformance(self):
        """The immutable policy inherited from this graph's physical owner."""
        return self.store.backend.conformance

    @property
    def last_inference(self):
        """The owner's latest successful invocation; provisional in a transaction."""
        return self.store.backend._last_inference

    def copy(self):
        """Own an independent native copy of this scope, including pending writes."""
        from ._formulas import FormulaCopy, holds_formulas
        from .graph import Graph, RDFLibStore, StoreDataset

        dataset = isinstance(self, RDFLibDataset)
        if holds_formulas(self):
            store = RDFLibStore(
                Store(conformance=self.conformance.requested),
                default_identifier=self.store.default_identifier,
                namespaces=self.store._namespaces,
            )
            if dataset:
                result = StoreDataset._from_store(
                    store,
                    default_union=self.default_union,
                    default_graph_base=self.default_graph.base,
                )
                FormulaCopy(store).dataset(self, result)
            else:
                result = Graph(
                    store=store, identifier=self.identifier, base=self.base, bind_namespaces="none"
                )
                FormulaCopy(store).graph(self, result)
            return result
        graph = None if dataset else self.store._graph(self)
        native = self.store.backend._native.fork_graph(graph)
        store = RDFLibStore(
            Store._from_native(native),
            default_identifier=self.store.default_identifier,
            namespaces=self.store._namespaces,
        )
        if dataset:
            return StoreDataset._from_store(
                store,
                default_union=self.default_union,
                default_graph_base=self.default_graph.base,
            )
        return Graph(
            store=store, identifier=self.identifier, base=self.base, bind_namespaces="none"
        )
