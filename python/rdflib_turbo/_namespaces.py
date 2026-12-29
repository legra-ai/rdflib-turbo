"""Store-owned namespace metadata with constant-time lookup in both directions."""

from contextlib import contextmanager
from functools import cache
from threading import Condition, get_ident

from rdflib import Graph as RDFLibGraph
from rdflib import URIRef
from rdflib.namespace import NamespaceManager


class NamespaceBindings:
    """The two maps, a guard for their short changes, and at most one reservation.

    Nothing under the guard runs code of a caller or waits for another thread, so waiting
    for it is short and safe. A reservation lasts as long as a native commit and does not
    hold the guard: readers see the published maps, and a change fails at once (ADR 0064).
    """

    def __init__(self, source=()):
        self.revision = 0
        self._guard = Condition()
        self._changing = False
        self._publication = None
        self._publisher = None
        if isinstance(source, NamespaceBindings):
            self._namespaces, self._prefixes = source._snapshot_maps()
        else:
            self._namespaces = dict(source)
            self._prefixes = {
                namespace: prefix for prefix, namespace in reversed(self._namespaces.items())
            }

    def __reduce__(self):
        return type(self), (tuple(self._namespaces.items()),)

    def namespace(self, prefix):
        return self._namespaces.get(prefix)

    def items(self):
        """The bindings at this moment: another thread can bind while the caller iterates."""
        with self._guard:
            return tuple(self._namespaces.items())

    def prefix(self, namespace):
        return self._prefixes.get(namespace)

    def bind(self, prefix, namespace, override=True):
        # Caller coercion can execute arbitrary Python and release the GIL. Do
        # it before acquiring the guard, then fail if publication began meanwhile.
        prefix, namespace = str(prefix), URIRef(namespace)
        self._begin_change()
        try:
            self.revision += 1
            bound_namespace = self._namespaces.get(prefix)
            bound_prefix = self._prefixes.get(namespace)
            if bound_prefix is None:
                bound_prefix = self._prefixes.get(bound_namespace)
            if override:
                if bound_prefix is not None:
                    del self._namespaces[bound_prefix]
                if bound_namespace is not None:
                    del self._prefixes[bound_namespace]
                self._prefixes[namespace] = prefix
                self._namespaces[prefix] = namespace
            else:
                key = bound_namespace if bound_namespace is not None else namespace
                value = bound_prefix if bound_prefix is not None else prefix
                self._prefixes[key] = value
                self._namespaces[value] = key
        finally:
            self._end_change()

    def seed(self, initial):
        """Take the bindings of `initial` into an empty index."""
        self._begin_change()
        try:
            self.revision += 1
            self._namespaces.update(initial._namespaces)
            self._prefixes.update(initial._prefixes)
        finally:
            self._end_change()

    def copy(self):
        return type(self)(self)

    def _begin_change(self):
        self._guard.acquire()
        # Only a signal handler or finalizer of this thread can find a change going on.
        if self._changing or self._publication is not None:
            self._guard.release()
            raise RuntimeError("Namespace bindings are busy during mutation or publication")
        self._changing = True

    def _end_change(self):
        self._changing = False
        self._guard.release()

    @contextmanager
    def initializing(self):
        """Keep other threads out while RDFLib's manager binds its initial set.

        The first read of a graph's prefixes does that, so it waits for a commit instead of
        failing. A finalizer that runs inside the commit cannot wait for its own thread.
        """
        with self._guard:
            while self._publication is not None and self._publisher != get_ident():
                self._guard.wait()
            yield

    def _snapshot_maps(self):
        with self._guard:
            return self._namespaces.copy(), self._prefixes.copy()

    def prepare_replacement(self, source):
        self._begin_change()
        try:
            revision = self.revision + 1
        finally:
            self._end_change()
        namespaces, prefixes = source._snapshot_maps()
        return revision, namespaces, prefixes

    def reserve_replacement(self, prepared, expected_revision):
        self._begin_change()
        try:
            if self.revision != expected_revision or prepared[0] != expected_revision + 1:
                raise RuntimeError("Namespace bindings changed during transaction preparation")
            self._publisher = get_ident()
            self._publication = prepared
        finally:
            self._end_change()

    def publish_replacement(self, prepared):
        if self._publication is not prepared:
            raise RuntimeError("Namespace publication does not own this reservation")
        # All allocations and revision arithmetic precede native commit. These
        # independent maps cannot be changed through an escaped transaction view.
        with self._guard:
            self.revision, self._namespaces, self._prefixes = prepared
            self._end_publication()

    def cancel_replacement(self, prepared):
        if self._publication is not prepared:
            raise RuntimeError("Namespace publication does not own this reservation")
        with self._guard:
            self._end_publication()

    def _end_publication(self):
        self._publication = self._publisher = None
        self._guard.notify_all()


@cache
def _initial_bindings(names):
    """The bindings that RDFLib's manager gives an empty store for a named set."""
    # bounded: one entry for each of RDFLib's few namespace sets, each some 30 prefixes.
    graph = RDFLibGraph(bind_namespaces=names)
    return NamespaceBindings(graph.namespaces())


def stage_namespaces(graph):
    """Give the private graph of a parse its initial bindings, before the document's.

    RDFLib's manager binds its whole set one by one and indexes it for abbreviating
    IRIs. A parse only adds bindings and then drops the manager, so an empty store
    takes the finished set at once.
    """
    if graph.__dict__["_Graph__namespace_manager"] is not None:
        return
    names, bindings = graph._bind_namespaces, graph.store._namespaces
    if names in ("rdflib", "core") and not bindings.items():
        bindings.seed(_initial_bindings(names))
        names = "none"
    graph.namespace_manager = NamespaceManager(graph, names)
