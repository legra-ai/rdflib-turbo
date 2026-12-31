"""N3 formulas and variables, held by RDFLib's own Memory store (ADR 0094).

The native store has no formulas. A graph that takes its first one, or its first
variable, moves to RDFLib's formula-aware Memory, with all graphs that share its
store. The object ``graph.store`` stays the same: only the owner behind it
changes, so every holder of it sees the move.
"""

import json

from rdflib import BNode, URIRef, Variable
from rdflib import Graph as RDFLibGraph
from rdflib.graph import QuotedGraph
from rdflib.plugins.stores.memory import Memory
from rdflib.util import from_n3

from . import _reads
from ._conformance import _UNSET, resolve_conformance
from ._native import read_formulas
from ._operations import _term
from .store import InferenceOperations, Store


class FormulaGraphError(NotImplementedError):
    """An operation that only the native store has, on a graph with formulas or variables."""

    def __init__(self, subject="This operation"):
        super().__init__(
            f"{subject} does not support N3 formulas ({{ ... }}) and variables (?x). RDFLib's "
            "Memory store holds a graph that has them, together with every graph of its store"
        )


class FormulaOwner(InferenceOperations):
    """What an in-memory Store becomes with its first formula or variable.

    Reading ``_native`` raises, so an operation without a counterpart in RDFLib
    fails instead of missing statements.
    """

    @property
    def _native(self):
        raise FormulaGraphError()

    @property
    def conformance(self):
        return self._conformance

    def _require_conformance(self, requested):
        if requested is _UNSET:
            return
        if resolve_conformance(requested).canonical != self._conformance.canonical:
            raise ValueError(f"This graph was created with {self._conformance.canonical!r}")

    def __getstate__(self):
        # The native profile object has no pickled form; its name has.
        # An inference from before the move has none either.
        return {
            **self.__dict__,
            "_conformance": self._conformance.requested,
            "_last_inference": None,
        }

    def __setstate__(self, state):
        self.__dict__.update(state, _conformance=resolve_conformance(state["_conformance"]))

    def close(self):
        """Release all statements."""
        self._memory = Memory()

    def update(self, source, *, conformance=_UNSET):
        raise FormulaGraphError("Store.update")

    def transaction(self, **options):
        raise FormulaGraphError("An explicit transaction")


def holds_formulas(graph):
    return isinstance(graph.store.backend, FormulaOwner)


def _copy_rows(store, memory):
    """Copy the committed statements and declared graphs of a native store."""
    # bounded: one Graph for each named graph of the store, which Memory keeps anyway.
    contexts = {}

    def context(identifier):
        found = contexts.get(identifier)
        if found is None:
            found = contexts[identifier] = RDFLibGraph(store, identifier, bind_namespaces="none")
        return found

    for name in json.loads(store.backend._native.named_graphs()):
        memory.add_graph(context(from_n3(name)))
    for subject, predicate, obj, identifier in _reads.physical_rows(
        store, (None, None, None), None
    ):
        memory.add((subject, predicate, obj), context(identifier))


def move_to_memory(store, fill=None):
    """Give the shared owner of `store` a formula-aware Memory.

    ``fill`` gets the function that adds the statements that need the move.
    Nobody sees the Memory before it is complete, and an error leaves the
    native store as it was.
    """
    backend = store.backend
    if isinstance(backend, FormulaOwner):
        if fill is not None:
            # A store with an `add` of its own records what it adds.
            fill(store.__dict__.get("add") or MemoryView(store).add)
        return
    if type(backend) is not Store:
        raise FormulaGraphError("An explicit transaction")
    if backend._persistent:
        raise FormulaGraphError("A persistent Store")
    native = backend._native
    # Holds off other writers until the native store is retired.
    writer = native.transaction()
    try:
        memory = Memory()
        _copy_rows(store, memory)
        if fill is not None:
            fill(memory.add)
        backend._conformance = backend.conformance
        backend._memory = memory
        backend._default_identifier = store.default_identifier
        backend.__class__ = FormulaOwner
        del backend.__dict__["_native"]
        # A thread that still holds the native store gets an error, not a write that
        # nobody sees. Open cursors keep their snapshots.
        native._retire()
    finally:
        writer.rollback()


class MemoryView:
    """RDFLib's Store contract over the Memory of one FormulaOwner.

    Two store objects may give the one default graph of their owner different
    names. The Memory knows it by the name of the store object that moved.
    """

    def __init__(self, store):
        self._store = store
        self._memory = store.backend._memory
        self._inner = store.backend._default_identifier
        self._outer = store.default_identifier

    def _absent(self, context):
        """Whether the store object of `context` never had a graph with this name.

        The default graph of the owner has the name in the Memory, not in this store.
        """
        return (
            context is not None
            and self._inner != self._outer
            and getattr(context, "identifier", context) == self._inner
        )

    def _context(self, context):
        if context is None or self._inner == self._outer:
            return context
        if self._absent(context):
            raise FormulaGraphError(f"A second graph with the name {self._inner.n3()}")
        if getattr(context, "identifier", context) == self._outer:
            return RDFLibGraph(self._store, self._inner, bind_namespaces="none")
        return context

    def _outward(self, contexts):
        for context in contexts:
            if (
                context is not None
                and self._inner != self._outer
                and context.identifier == self._inner
            ):
                yield RDFLibGraph(self._store, self._outer, bind_namespaces="none")
            else:
                yield context

    def add(self, triple, context, quoted=False):
        self._memory.add(triple, self._context(context), quoted)

    def remove(self, triple, context):
        if self._absent(context):
            return
        self._memory.remove(triple, self._context(context))

    def triples(self, pattern, context):
        if self._absent(context):
            return
        for triple, contexts in self._memory.triples(pattern, self._context(context)):
            yield triple, self._outward(contexts)

    def count(self, context):
        if self._absent(context):
            return 0
        return self._memory.__len__(self._context(context))

    def contexts(self, triple):
        return self._outward(self._memory.contexts(triple))

    def add_graph(self, graph):
        self._memory.add_graph(self._context(graph))

    def remove_graph(self, graph):
        if self._absent(graph):
            return
        self._memory.remove_graph(self._context(graph))


class FormulaCopy:
    """Copies statements between stores, together with the formulas they name.

    Each QuotedGraph is copied once, with its own statements, under its own
    identifier. A native target without formulas stays native.
    """

    def __init__(self, store):
        self._store = store
        # bounded: one entry for each formula that the copy holds.
        self._formulas = {}
        self._pending = []

    def _term(self, term):
        if not isinstance(term, QuotedGraph):
            return term
        copied = self._formulas.get(term.identifier)
        if copied is None:
            copied = QuotedGraph(self._store, term.identifier)
            self._formulas[term.identifier] = copied
            self._pending.append((term, copied))
        return copied

    def _statements(self, source, target):
        for subject, predicate, obj in source:
            target.add((self._term(subject), self._term(predicate), self._term(obj)))

    def _finish(self):
        """Copy the formulas found so far, and those nested in them."""
        while self._pending:
            self._statements(*self._pending.pop())

    def graph(self, source, target):
        """Copy one graph."""
        self._statements(source, target)
        self._finish()

    def dataset(self, source, target):
        """Copy the default graph, all named graphs and all formulas."""
        default = source.default_graph.identifier
        for context in source.graphs():
            if isinstance(context, QuotedGraph):
                self._term(context)
            else:
                named = context.identifier != default
                self._statements(
                    context, target.graph(context.identifier) if named else target.default_graph
                )
        self._finish()

    def store(self, source):
        """Copy all graphs of a native store object, each under its own name."""
        for context in source.contexts():
            identifier = getattr(context, "identifier", context)
            self._statements(
                RDFLibGraph(source, identifier, bind_namespaces="none"),
                RDFLibGraph(self._store, identifier, bind_namespaces="none"),
            )
        self._finish()


class FormulaDocument(Exception):
    """An N3 document with formulas or variables, which a private stage refused."""

    def __init__(self, text, base):
        super().__init__()
        self._text = text
        self._base = base

    def add_to(self, graph):
        """Read the whole document, then add it to `graph` in one step."""
        rows, formulas, prefixes = read_formulas(self._text, self._base)
        store = graph.store
        # bounded: the formulas of one document, which the graph keeps anyway.
        # Formulas are numbered from one: zero is the document itself.
        scopes = [graph, *(QuotedGraph(store, BNode()) for _ in range(formulas))]

        def resolve(term):
            if "type" in term:
                return _term(term)
            variable = term.get("variable")
            return scopes[term["formula"]] if variable is None else Variable(variable)

        def fill(add):
            for formula, *terms in json.loads(rows):
                add(tuple(map(resolve, terms)), scopes[formula], formula > 0)

        move_to_memory(store, fill)
        for prefix, namespace in prefixes:
            graph.bind(prefix, URIRef(namespace))
