"""``LOAD`` in SPARQL Update, read by ``Graph.parse`` as RDFLib does it (ADR 0101)."""

import json
import logging
from io import BytesIO
from typing import NamedTuple, Self

from rdflib import URIRef
from rdflib.parser import InputSource, create_input_source

from ._formulas import holds_formulas
from ._operations import _encode
from ._silent import is_failure

_logger = logging.getLogger("rdflib_turbo")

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
        """The document at an address, in the first format in which it can be read.

        RDFLib tries the next format after any error, so it can lose one of the program.
        """
        errors = []
        for name in _FORMATS:
            try:
                document = cls.fetch(address, name)
                graph = graph_type(bind_namespaces="none")
                document.parse_into(graph)
            except Exception as error:
                if not is_failure(error):
                    raise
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
            failure = LoadError(
                "You performed a query operation requiring a dataset (i.e. ConjunctiveGraph), "
                "but operating currently on a single graph."
            )
            if not silent:
                raise failure
            return cls._nothing(index, address, failure)
        # A program turns this off to keep SPARQL away from files and other servers.
        if sparql.SPARQL_LOAD_GRAPHS:
            try:
                document = _Document.read(address, graph_type)
            except LoadError as failure:
                if not silent:
                    raise
                return cls._nothing(index, address, failure)
        return cls(index, address, destination, document)

    @classmethod
    def _nothing(cls, index: int, address: str, failure: LoadError) -> Self:
        """A ``LOAD SILENT`` that failed. The log says why."""
        _logger.warning("LOAD SILENT <%s> failed: %r", address, failure.__cause__ or failure)
        return cls(index, None, None, None)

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
