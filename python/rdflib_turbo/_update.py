"""Update requests that need documents or answers from elsewhere (ADRs 0101 and 0096)."""

import json
from collections.abc import Sequence
from typing import Any

from ._formulas import move_to_memory
from ._functions import registered
from ._load import Load, Scope
from ._operations import _term
from ._service import ATTEMPTS, ServiceError, Services
from .store import Transaction


class SteppedUpdate:
    """An update request with ``LOAD`` or ``SERVICE``.

    The engine changes nothing in such a request and tells what it needs. All documents
    and answers are there before a transaction opens. The operations then run in their
    order, in one transaction.
    """

    def __init__(
        self, source: str, bindings: str, scope: Scope, needs: tuple[int, Sequence[Any], bool]
    ):
        self.source, self.bindings, self.scope = source, bindings, scope
        self.count, self.loads, self.has_services = needs

    def _answers(self, backend: Any) -> Services | None:
        if not self.has_services:
            return None
        scope = (self.bindings, *self.scope)
        return Services.of(backend, self.source, scope, update=True).ask()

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
                if services is None or services.is_current(staged):
                    self._apply(staged, graph_type, loads, services)
                    return
        raise ServiceError("The graph changed each time while SERVICE got its answers")

    def _run_in_memory(self, graph, loads) -> None:
        """Move the graph to RDFLib's Memory first, as for every other document with formulas."""
        move_to_memory(graph.store)
        from ._formula_sparql import LocalUpdateProcessor

        bindings = {name: _term(term) for name, term in json.loads(self.bindings).items()}
        LocalUpdateProcessor(graph, loads).update(self.source, bindings)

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
            native.update_part(self.source, self.bindings, *self.scope, start, stop, registered())
        else:
            services.native.update(native, start, stop, registered())
