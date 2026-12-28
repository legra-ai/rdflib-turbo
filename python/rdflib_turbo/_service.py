"""``SERVICE`` in SPARQL: requests to other endpoints (ADR 0096)."""

import logging
from typing import Any, Self
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, urlopen

from ._native import NativeServices
from .store import Transaction

_logger = logging.getLogger("rdflib_turbo")
_HEADERS = {"Accept": "application/sparql-results+json", "User-Agent": "rdflib-turbo"}
# As in RDFLib: a short query goes into the address, where caches can use it.
_LONGEST_GET = 600
# bounded: how often another writer may change what the services were asked for.
ATTEMPTS = 5


class ServiceError(RuntimeError):
    """An endpoint cannot be asked, or its answer cannot be used."""


class Endpoint:
    """A SPARQL endpoint. Requests go through ``urllib``, with the program's own opener."""

    def __init__(self, address: str):
        self.address = address

    def _request(self, query: str) -> Request:
        # An endpoint is on the network: `urllib` would also open files.
        if urlsplit(self.address).scheme.lower() not in ("http", "https"):
            raise ServiceError(f"SERVICE <{self.address}> has no http or https address")
        settings = urlencode({"query": query, "output": "json"})
        if len(query) < _LONGEST_GET:
            separator = "&" if "?" in self.address else "?"
            return Request(self.address + separator + settings, headers=_HEADERS)
        return Request(self.address, data=settings.encode(), headers=_HEADERS)

    def ask(self, query: str) -> bytes:
        """The answer to a query. An error of ``urllib`` stays as it is."""
        with urlopen(self._request(query)) as response:
            if response.status != 200:
                raise ServiceError(f"SERVICE <{self.address}> gave status {response.status}")
            return response.read()


class Services:
    """The ``SERVICE`` parts of one query or update."""

    def __init__(self, native: NativeServices):
        self.native = native

    @classmethod
    def of(cls, backend: Any, source: str, scope: tuple, update: bool = False) -> Self | None:
        """The services of a statement, or ``None`` if it has none."""
        # Most statements end here.
        if "service" not in source.lower():
            return None
        native = backend._native
        make = (
            NativeServices.on_transaction
            if isinstance(backend, Transaction)
            else NativeServices.on_store
        )
        services = make(native, source, scope, update)
        return None if services is None else cls(services)

    def ask(self) -> Self:
        """Get the answers of all services, in the order in which they depend on each other."""
        while (service := self.native.next()) is not None:
            address, silent, requests = service
            endpoint = Endpoint(address)
            try:
                for request in range(requests):
                    self.native.answer(request, endpoint.ask(self.native.request(request)))
            except Exception as error:
                if not silent:
                    raise
                _logger.warning("SERVICE SILENT <%s> failed: %r", address, error)
                self.native.fail()
            else:
                self.native.finish()
        return self


def prepared_text(query: Any) -> str | None:
    """The text of a prepared RDFLib query with ``SERVICE``, for the engine's parser.

    The algebra of RDFLib has no more than the source of such a part.
    """
    text = getattr(query, "_original_args", ("",))[0]
    if "service" not in text.lower():
        return None
    prologue = query.prologue
    lines = [f"BASE <{prologue.base}>"] if prologue.base else []
    lines += [
        f"PREFIX {prefix}: <{namespace}>"
        for prefix, namespace in prologue.namespace_manager.namespaces()
    ]
    return "\n".join([*lines, text])
