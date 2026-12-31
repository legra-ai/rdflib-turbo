"""``LOAD`` in SPARQL Update, read by ``Graph.parse`` as RDFLib does it (ADR 0101)."""

import json
from io import BytesIO
from typing import Any, NamedTuple, Self

from rdflib import URIRef
from rdflib.parser import InputSource, create_input_source

from ._formulas import holds_formulas, move_to_memory
from ._functions import registered
from ._native import update_loads
from ._operations import _encode, _term
from .store import Transaction

# bounded: the formats that RDFLib tries for every address, in its order.
_FORMATS = ("turtle", "xml", "n3", "nt")


# The graph that an update reads and writes without GRAPH, and whether a WHERE searches all.
Scope = tuple[str | None, bool]


class LoadError(RuntimeError):
    """No document that ``LOAD`` can read at an address."""


class _Document(NamedTuple):
    """A document that a graph of its own could read, with what its reader needs."""

    format: str
    content: bytes
    public_id: str | None
    system_id: str | None
    encoding: str | None
    # Whether it has N3 formulas or variables.
    formulas: bool = False

    @classmethod
    def fetch(cls, address: str, name: str) -> Self:
        """Ask for a document in one format, through RDFLib's own opener."""
        source = create_input_source(URIRef(address), format=name)
        try:
            content = source.getByteStream().read()
        finally:
            source.close()
        return cls(name, content, source.getPublicId(), source.getSystemId(), source.getEncoding())

    @classmethod
    def read(cls, address: str, graph_type) -> Self:
        """The document at an address, in the first format in which it can be read."""
        errors = []
        for name in _FORMATS:
            try:
                document = cls.fetch(address, name)
                graph = graph_type(bind_namespaces="none")
                document.parse_into(graph)
            except Exception as error:
                errors.append(error)
            else:
                return document._replace(formulas=holds_formulas(graph))
        # RDFLib's text. The first error says why, for example that access was refused.
        raise LoadError(f"Could not load {address} as either RDF/XML, N3 or NTriples") from errors[
            0
        ]

    def parse_into(self, graph) -> None:
        source = InputSource(self.system_id)
        source.setPublicId(self.public_id)
        source.setEncoding(self.encoding)
        source.setByteStream(BytesIO(self.content))
        graph.parse(source, format=self.format)


class Load(NamedTuple):
    """One ``LOAD`` operation, and the document it adds, if any."""

    index: int
    address: str | None
    destination: str | None
    document: _Document | None

    @classmethod
    def prepare(cls, operation, graph, graph_type) -> Self:
        # Only LOAD needs RDFLib's own engine, for its switch.
        from rdflib.plugins import sparql

        index, address, silent, destination = operation
        document = None
        needs_dataset = destination is not None or not sparql.SPARQL_LOAD_GRAPHS
        if needs_dataset and isinstance(graph, graph_type):
            if silent:
                return cls(index, None, None, None)
            raise LoadError(
                "You performed a query operation requiring a dataset (i.e. ConjunctiveGraph), "
                "but operating currently on a single graph."
            )
        # A program turns this off to keep SPARQL away from files and other servers.
        if sparql.SPARQL_LOAD_GRAPHS:
            try:
                document = _Document.read(address, graph_type)
            except LoadError:
                if not silent:
                    raise
                return cls(index, None, None, None)
        return cls(index, address, destination, document)

    def add_to(self, staged, graph_type, scope: Scope = (None, False)) -> None:
        if self.document is not None:
            target = staged
            if self.destination is not None:
                name = URIRef(self.destination)
                target = graph_type(staged.store, name, staged.namespace_manager)
            # Logged when the document was checked, so not again.
            target._ignored = []
            try:
                self.document.parse_into(target)
            finally:
                del target._ignored
        elif self.address is not None and self.destination is None:
            # As in RDFLib, the address then names a graph that is already here.
            copy = "INSERT { ?s ?p ?o } WHERE { GRAPH ?address { ?s ?p ?o } }"
            bindings = {"address": URIRef(self.address)}
            if holds_formulas(staged):
                staged.update(copy, initBindings=bindings)
            else:
                staged.store.backend._native.update(
                    copy,
                    json.dumps({"address": _encode(bindings["address"])}),
                    *scope,
                )


class LoadingUpdate:
    """An update request with at least one ``LOAD``.

    All documents are fetched and checked before a transaction opens. They then go
    into the graph in their turn between the other operations, in one transaction.
    """

    def __init__(self, source: str, bindings: str, scope: Scope, count: int, loads: list[Any]):
        self.source, self.bindings, self.scope = source, bindings, scope
        self.count, self.loads = count, loads

    @classmethod
    def of(cls, source: str, bindings: str, scope: Scope) -> Self | None:
        """The request, or ``None`` if it loads nothing."""
        count, loads = update_loads(source, True)
        return cls(source, bindings, scope, count, loads) if loads else None

    def run(self, graph, graph_type) -> None:
        loads = [Load.prepare(operation, graph, graph_type) for operation in self.loads]
        if any(load.document is not None and load.document.formulas for load in loads):
            self._run_in_memory(graph, loads)
            return
        if isinstance(graph.store.backend, Transaction):
            self._apply(graph, graph_type, loads)
            return
        with graph._staged() as staged:
            self._apply(staged, graph_type, loads)

    def _run_in_memory(self, graph, loads) -> None:
        """Move the graph to RDFLib's Memory first, as for every other document with formulas."""
        move_to_memory(graph.store)
        from ._formula_sparql import LocalUpdateProcessor

        bindings = {name: _term(term) for name, term in json.loads(self.bindings).items()}
        LocalUpdateProcessor(graph, loads).update(self.source, bindings)

    def _apply(self, staged, graph_type, loads) -> None:
        position = 0
        for load in loads:
            self._run_operations(staged, position, load.index)
            load.add_to(staged, graph_type, self.scope)
            position = load.index + 1
        self._run_operations(staged, position, self.count)

    def _run_operations(self, staged, start: int, stop: int) -> None:
        if start < stop:
            staged.store.backend._native.update_part(
                self.source, self.bindings, *self.scope, start, stop, registered()
            )
