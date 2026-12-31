"""Native graph ownership operations, independent from RDFLib RDF transport."""

from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph

from ._pickling import dataset_settings, initial_names, restore_dataset, restore_graph
from .store import Store


class GraphOwnership:
    @property
    def namespace_manager(self):
        """RDFLib's manager. The first read binds its initial set, also for other threads."""
        manager = self.__dict__["_Graph__namespace_manager"]
        if manager is None:
            manager = self.store._namespaces.manage(self)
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

    def first_rdf12_terms(self) -> tuple[str | None, str | None]:
        """The first literal with a base direction and the first triple term, as RDF 1.2 text.

        ``None`` stands for each that the graph doesn't have. A dataset is searched in all its
        graphs. RDFLib and the formats and engines made for it have no such terms, so this tells
        whether they can take the data.
        """
        from ._rdf12_output import first_terms

        return first_terms(self)

    def copy(self):
        """Own an independent native copy of this scope, including pending writes."""
        from ._formulas import FormulaCopy, holds_formulas
        from .graph import RDFLibStore, StoreDataset

        dataset = isinstance(self, RDFLibDataset)
        if holds_formulas(self):
            store = RDFLibStore(
                Store(conformance=self.conformance.requested),
                default_identifier=self.store.default_identifier,
                namespaces=self.store._namespaces,
            )
            if dataset:
                result = restore_dataset(StoreDataset, store, *dataset_settings(self))
                FormulaCopy(store).dataset(self, result)
            else:
                result = restore_graph(store, self.identifier, self.base, initial_names(self))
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
            return restore_dataset(StoreDataset, store, *dataset_settings(self))
        return restore_graph(store, self.identifier, self.base, initial_names(self))
