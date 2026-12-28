"""Update requests that need documents or answers from elsewhere (ADRs 0095 and 0096)."""

import json
from collections.abc import Sequence
from typing import Any, Self

from ._formulas import move_to_memory
from ._load import Load, Scope
from ._native import update_loads
from ._operations import _term
from ._service import ATTEMPTS, ServiceError, Services
from .store import Transaction


class SteppedUpdate:
    """An update request with ``LOAD`` or ``SERVICE``.

    All documents and answers are there before a transaction opens. The operations
    then run in their order, in one transaction.
    """

    def __init__(self, source: str, bindings: str, scope: Scope):
        self.source, self.bindings, self.scope = source, bindings, scope
        self.count = 0
        self.loads: Sequence[Any] = ()
        self.has_services = False

    @classmethod
    def of(cls, backend: Any, source: str, bindings: str, scope: Scope) -> Self | None:
        """The request, or ``None`` if the engine can do all of it by itself."""
        # Most updates end here.
        text = source.lower()
        if "load" not in text and "service" not in text:
            return None
        request = cls(source, bindings, scope)
        request.count, request.loads = update_loads(source, True)
        request.has_services = request._services(backend) is not None
        return request if request.loads or request.has_services else None

    def _services(self, backend: Any) -> Services | None:
        return Services.of(backend, self.source, (self.bindings, *self.scope), update=True)

    def _answers(self, backend: Any) -> Services | None:
        return self._services(backend).ask() if self.has_services else None

    def run(self, graph, graph_type) -> None:
        loads = [Load.prepare(operation, graph, graph_type) for operation in self.loads]
        if any(load.document is not None and load.document.formulas for load in loads):
            self._run_in_memory(graph, loads)
            return
        backend = graph.store.backend
        if isinstance(backend, Transaction):
            self._apply(graph, graph_type, loads, self._answers(backend))
            return
        for _ in range(ATTEMPTS):
            services = self._answers(backend)
            with graph._staged() as staged:
                if services is None or services.native.is_current(staged.store.backend._native):
                    self._apply(staged, graph_type, loads, services)
                    return
        raise ServiceError("The graph changed each time while SERVICE got its answers")

    def _run_in_memory(self, graph, loads) -> None:
        """Move the graph to RDFLib's Memory first, as for every other document with formulas."""
        move_to_memory(graph.store)
        from ._formula_sparql import LocalUpdateProcessor

        bindings = {name: _term(term) for name, term in json.loads(self.bindings).items()}
        LocalUpdateProcessor(graph).update(self.source, bindings, loads=loads)

    def _apply(self, staged, graph_type, loads, services: Services | None) -> None:
        position = 0
        for load in loads:
            self._run_operations(staged, services, position, load.index)
            load.add_to(staged, graph_type, self.scope)
            position = load.index + 1
        self._run_operations(staged, services, position, self.count)

    def _run_operations(self, staged, services: Services | None, start: int, stop: int) -> None:
        native = staged.store.backend._native
        if start == stop:
            return
        if services is None:
            native.update_part(self.source, self.bindings, *self.scope, start, stop)
        else:
            services.native.update(native, start, stop)
