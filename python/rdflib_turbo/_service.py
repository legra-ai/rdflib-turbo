"""``SERVICE`` in SPARQL: requests to other endpoints (ADR 0096)."""

import logging
from itertools import repeat
from types import MethodType
from typing import Any, Self
from urllib.parse import urldefrag, urlencode, urlsplit
from urllib.request import Request, urlopen

from rdflib import BNode
from rdflib.paths import Path

from ._functions import registered
from ._native import NativeServices
from ._silent import is_failure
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
        # What comes after a fragment would be part of it, and never be sent.
        address = urldefrag(self.address).url
        if len(query) < _LONGEST_GET:
            separator = "&" if "?" in address else "?"
            return Request(address + separator + settings, headers=_HEADERS)
        return Request(address, data=settings.encode(), headers=_HEADERS)

    def ask(self, query: str) -> tuple[bytes, str]:
        """The answer to a query, and its type. An error of ``urllib`` stays as it is."""
        with urlopen(self._request(query)) as response:
            if response.status != 200:
                raise ServiceError(f"SERVICE <{self.address}> gave status {response.status}")
            return response.read(), response.headers.get("Content-Type", "none")

    def answer(self, native: NativeServices, request: int) -> Exception | None:
        """Ask one request, and give the engine the answer, or return why the endpoint failed.

        An error on our side, or of the program, is raised.
        """
        query = native.request(request)
        try:
            answer, content_type = self.ask(query)
        except ServiceError as error:
            return error
        except Exception as error:
            if not is_failure(error):
                raise
            return error
        try:
            native.answer(request, answer)
        except ValueError as error:
            failure = ServiceError(
                f"SERVICE <{self.address}> gave an answer that cannot be used "
                f"(Content-Type: {content_type}): {error}"
            )
            failure.__cause__ = error
            return failure
        return None


def mentions(statement: str, *keywords: str) -> bool:
    """Whether a statement may have one of these keywords, written here in lower case.

    The words may also be part of a name or a literal, so only a parser can say yes. An
    escape can stand for any letter of a keyword.
    """
    text = statement.lower()
    return "\\u" in text or any(keyword in text for keyword in keywords)


class Services:
    """The ``SERVICE`` parts of one query or update."""

    def __init__(self, native: NativeServices):
        self.native = native

    @classmethod
    def of(cls, backend: Any, source: str, scope: tuple, update: bool = False) -> Self | None:
        """The services of a statement, or ``None`` if it has none."""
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
        while (service := self.native.next(registered())) is not None:
            address, silent, requests = service
            endpoint = Endpoint(address)
            failures = (endpoint.answer(self.native, request) for request in range(requests))
            failure = next(filter(None, failures), None)
            if failure is None:
                self.native.finish()
            elif silent:
                _logger.warning("SERVICE SILENT <%s> failed: %r", address, failure)
                self.native.fail()
            else:
                raise failure
        return self

    def query(self) -> tuple[str, Any]:
        """The kind and output of the query, with the answers in it."""
        return self.native.query(registered())

    def is_current(self, graph: Any) -> bool:
        """Whether the endpoints got every value that this transaction would give them."""
        return self.native.is_current(graph.store.backend._native, registered())


def prepared_text(query: Any) -> str | None:
    """The text of a prepared RDFLib query with ``SERVICE``, for the engine's parser.

    The algebra of RDFLib has no more than the source of such a part.
    """
    text = getattr(query, "_original_args", ("",))[0]
    if not mentions(text, "service"):
        return None
    prologue = query.prologue
    lines = [f"BASE <{prologue.base}>"] if prologue.base else []
    lines += [
        f"PREFIX {prefix}: <{namespace}>"
        for prefix, namespace in prologue.namespace_manager.namespaces()
    ]
    return "\n".join([*lines, text])


def refuse_changed_algebra(query: Any, text: str) -> None:
    """Raise if a caller changed the algebra, because SERVICE runs from the text.

    The first call parses the text again. The query keeps the result for the later ones.
    """
    known, algebra = getattr(query, "_from_text", (None, None))
    if known != text:
        algebra = _algebra_of(text, type(query))
        query._from_text = text, algebra
    if not _same(query.algebra, algebra, {}):
        raise NotImplementedError(
            "The algebra of this prepared statement was changed. SERVICE runs from the text: "
            "change the text and prepare that"
        )


def _algebra_of(text: str, kind: type) -> Any:
    from rdflib.plugins.sparql.algebra import translateQuery, translateUpdate
    from rdflib.plugins.sparql.sparql import Update

    from ._sparql_text import parse_query, parse_update

    if issubclass(kind, Update):
        return translateUpdate(parse_update(text)).algebra
    return translateQuery(parse_query(text)).algebra


def _same(one: Any, other: Any, nodes: dict[BNode, BNode]) -> bool:
    """Whether two algebras are equal. Each parse names its blank nodes anew."""
    # RDFLib's parser loads this package, and takes a while. Most programs never need it.
    from pyparsing import ParseResults

    if type(one) is not type(other):
        return False
    if isinstance(one, BNode):
        return nodes.setdefault(one, other) == other
    if isinstance(one, (list, tuple, ParseResults)):
        return len(one) == len(other) and all(map(_same, one, other, repeat(nodes)))
    if isinstance(one, (set, frozenset)):
        # The nodes in it are compared where the statement has them.
        named = [{item for item in items if not isinstance(item, BNode)} for items in (one, other)]
        return len(one) == len(other) and named[0] == named[1]
    if isinstance(one, MethodType):
        return one.__func__ is other.__func__
    if isinstance(one, (dict, Path)):
        return _same(_contents(one), _contents(other), nodes)
    return one == other


def _contents(part: Any) -> list[tuple[str, Any]]:
    """The items and attributes, without the row that an evaluation leaves in an expression.

    The text has the base and prefixes of the prologue, so that is always the same.
    """
    items = (
        [item for item in dict.items(part) if item[0] != "prologue"]
        if isinstance(part, dict)
        else []
    )
    own = getattr(part, "__dict__", {})
    attributes = [(name, own[name]) for name in sorted(own) if name not in ("ctx", "prologue")]
    return [*items, *attributes]
