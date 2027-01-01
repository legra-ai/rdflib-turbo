"""Store-owned namespace metadata with constant-time lookup in both directions."""

import os
from functools import cache, wraps
from os import getpid
from threading import Condition, RLock, get_ident
from types import SimpleNamespace

from rdflib import URIRef
from rdflib.namespace import (
    NAME_START_CATEGORIES,
    NamespaceManager,
    get_longest_namespace,
    split_uri,
)

_MANAGER = "_Graph__namespace_manager"
_NAMED_SETS = frozenset(("rdflib", "core"))

# The forks between the process that loaded this module and this one, the thread that made the
# last one, and the guard of `NamespaceBindings._renew_guard`. A child gets new values.
_forks = 0
_forked_by = None
_renewing = RLock()


def _in_the_child():
    global _forks, _forked_by, _renewing
    _forks, _forked_by, _renewing = _forks + 1, get_ident(), RLock()


if hasattr(os, "register_at_fork"):  # Windows has no fork.
    os.register_at_fork(after_in_child=_in_the_child)


def _busy():
    return RuntimeError("Namespace bindings are busy during mutation or publication")


def _guarded(change):
    """Run a method under the guard. A `change` refuses to run inside another change.

    On CPython 3.14 a signal can raise after `with` has taken a lock and before it promises
    to give it back. The outermost method then gives it back: it knows that this thread did
    not have the guard before.
    """

    def decorate(method):
        @wraps(method)
        def run(self, *args):
            guard = self._guard if self._made_at == _forks else self._renew_guard()
            nested = guard._is_owned()
            if nested and change:
                raise _busy()
            try:
                with guard:
                    return method(self, *args)
            except BaseException:
                while not nested and guard._is_owned():
                    guard.release()
                raise

        return run

    return decorate


class NamespaceBindings:
    """The two maps, a guard for their short changes, and at most one publication.

    Nothing under the guard runs code of a caller or waits for another thread, so waiting
    for it is short and safe. A publication lasts as long as a native commit and does not
    hold the guard: readers see the present maps, and a change fails at once (ADR 0064).

    A signal handler or finalizer can run in the middle of a change of its own thread. The
    guard lets it in, so a change first asks whether this thread has the guard already.

    A forked child doesn't have the threads of its parent. If one of them had the guard, the
    child would wait for it forever, so it makes its own at the first use. The thread can also
    have been in the middle of a change. That's why every change first notes what it does, and
    all steps can be done twice: the child just does them again.
    """

    def __init__(self, source=()):
        self.revision = 0
        self._guard = RLock()
        self._made_at = _forks  # The process that made the guard.
        self._change = None  # The change that is being made.
        self._publication = None  # The staged bindings, the new maps, the process and thread.
        self._published = None  # A Condition, once a thread has had to wait.
        if isinstance(source, NamespaceBindings):
            self._namespaces, self._prefixes = source._snapshot_maps()
        else:
            self._namespaces = dict(source)
            self._prefixes = {
                namespace: prefix for prefix, namespace in reversed(self._namespaces.items())
            }

    def _renew_guard(self):
        """The guard of this process, at the first use after a fork."""
        with _renewing:
            if self._made_at != _forks:
                # The thread that forked can be inside a change of its own, as in a signal
                # handler. It goes on with it here, and gives the guard back.
                if get_ident() != _forked_by or not self._guard._is_owned():
                    self._guard, self._published = RLock(), None
                    if self._change is not None:
                        self._finish()
                self._made_at = _forks
            return self._guard

    def _make(self, *change):
        """Make a change: two new maps, or two entries that go and the pair that comes."""
        self._change = change
        self._finish()

    def _finish(self):
        """Do all steps of the noted change. Those that were done already change nothing."""
        if len(self._change) == 2:
            self._namespaces, self._prefixes = self._change
        else:
            old_prefix, old_namespace, prefix, namespace = self._change
            if old_prefix is not None:
                self._namespaces.pop(old_prefix, None)
            if old_namespace is not None:
                self._prefixes.pop(old_namespace, None)
            self._prefixes[namespace] = prefix
            self._namespaces[prefix] = namespace
        self._change = None

    def __reduce__(self):
        return NamespaceBindings, (tuple(self._namespaces.items()),)

    def namespace(self, prefix):
        return self._namespaces.get(prefix)

    @_guarded(change=False)
    def items(self):
        """The bindings at this moment: another thread can bind while the caller iterates."""
        return tuple(self._namespaces.items())

    def prefix(self, namespace):
        return self._prefixes.get(namespace)

    def bind(self, prefix, namespace, override=True):
        # Caller coercion can execute arbitrary Python and release the GIL. Do
        # it before acquiring the guard, then fail if publication began meanwhile.
        self._bind(str(prefix), URIRef(namespace), override)

    @_guarded(change=True)
    def _bind(self, prefix, namespace, override):
        if self._publication is not None:
            raise _busy()
        self.revision += 1
        bound_namespace = self._namespaces.get(prefix)
        bound_prefix = self._prefixes.get(namespace)
        if bound_prefix is None:
            bound_prefix = self._prefixes.get(bound_namespace)
        if override:
            if bound_prefix is not None and bound_prefix not in self._namespaces:
                raise KeyError(bound_prefix)  # As RDFLib, whose two maps can disagree.
            self._make(bound_prefix, bound_namespace, prefix, namespace)
        else:
            key = bound_namespace if bound_namespace is not None else namespace
            value = bound_prefix if bound_prefix is not None else prefix
            self._make(None, None, value, key)

    @_guarded(change=True)
    def make_up(self, namespace):
        """The prefix of `namespace`: the present one, or else a new `ns` with a number.

        If there is none, a commit of another thread may be about to give one. This waits
        for it, as `manage` does.
        """
        if self._prefixes.get(namespace) is None:
            self._settle()
        prefix = self._prefixes.get(namespace)
        if prefix is not None:
            return prefix
        number = 1
        while self._namespaces.get(f"ns{number}"):
            number += 1
        prefix = f"ns{number}"
        self.revision += 1
        # A caller can have bound this prefix to an empty namespace.
        self._make(None, self._namespaces.get(prefix), prefix, namespace)
        return prefix

    def copy(self):
        return NamespaceBindings(self)

    @_guarded(change=True)
    def manage(self, graph):
        """Give `graph` its manager, and this index the initial set that belongs to it.

        Both happen in one step. It waits for a commit of another thread. A finalizer
        inside a commit cannot wait for its own thread, and gets the error.
        """
        names = graph._bind_namespaces
        if names in _NAMED_SETS and self._publication is not None:
            self._settle()
        # Another thread may have been here first.
        manager = graph.__dict__[_MANAGER]
        if manager is None:
            if names in _NAMED_SETS:
                self._bind_set(names, graph)
                names = "none"
            manager = graph.__dict__[_MANAGER] = self.manager(graph, names)
        return manager

    def manager(self, graph, names="none"):
        """RDFLib's manager for a graph on this index."""
        return _Manager(graph, names)

    def _bind_set(self, names, graph=None):
        """Bind a named set as RDFLib's manager does, in full or not at all."""
        if self._namespaces:
            bound = self.copy()
            NamespaceManager(SimpleNamespace(store=bound), names)
            if not bound.revision:
                return
            maps = bound._namespaces, bound._prefixes
        else:
            namespaces, prefixes = _initial_maps(names)
            maps = namespaces.copy(), prefixes.copy()
        self.revision += 1
        self._make(*maps)

    def _settle(self):
        """Wait, under the guard, for the end of a commit."""
        while self._publication is not None:
            if self._never_ends_here():
                raise _busy()
            self._wait_for_end()

    def _never_ends_here(self):
        """Whether this thread would wait forever for the commit.

        This thread cannot end its own commit meanwhile. A process that was forked during a
        commit has a copy of the reservation, but not the thread that ends it.
        """
        process, thread = self._publication[2]
        return process != getpid() or thread == get_ident()

    def wait_for_commit(self):
        """Wait for the commit of another thread, if there is one that ends."""
        # Not inside a change of this thread, as in a signal handler: the wait would free it.
        if self._publication is not None and not self._guard._is_owned():
            self._wait_for_commit()

    @_guarded(change=False)
    def _wait_for_commit(self):
        while self._publication is not None and not self._never_ends_here():
            self._wait_for_end()

    def _wait_for_end(self):
        self._published = self._published or Condition(self._guard)
        self._published.wait()

    @_guarded(change=False)
    def _snapshot_maps(self):
        return self._namespaces.copy(), self._prefixes.copy()

    @_guarded(change=False)
    def stage(self):
        """A private copy for a transaction, which `reserve` and `publish` take back."""
        return StagedBindings(self)

    @_guarded(change=True)
    def reserve(self, staged):
        """Prepare the maps for `staged` before a native commit, and keep others from binding.

        If others have bound prefixes since it was staged, those stay, and the calls on
        `staged` come after them.
        """
        if self._publication is not None:
            raise _busy()
        self._publication = staged, self._maps_with(staged), (getpid(), get_ident())

    def _maps_with(self, staged):
        if self.revision == staged.base:
            return staged._snapshot_maps()
        merged = self.copy()
        staged.replay(merged)
        return merged._namespaces, merged._prefixes

    @_guarded(change=False)
    def publish(self, staged):
        """Take the reserved maps. All that can fail has happened in `reserve`."""
        if self._publication is None or self._publication[0] is not staged:
            raise RuntimeError("Namespace publication does not own this reservation")
        self._take(staged, self._publication[1])
        self._end_publication()

    def release(self, staged):
        """Give up the reservation for `staged`, if there still is one."""
        if self._publication is not None:
            self._release(staged)

    @_guarded(change=False)
    def _release(self, staged):
        if self._publication is not None and self._publication[0] is staged:
            self._end_publication()

    @_guarded(change=True)
    def take(self, staged):
        """Take the bindings of `staged` in one step, without a native commit."""
        self._settle()
        self._take(staged, self._maps_with(staged))

    def _take(self, staged, maps):
        self.revision += 1
        self._make(*maps)

    def _end_publication(self):
        # Waiting threads go on after the guard is free. An interrupt before that leaves the
        # reservation, which its owner releases.
        if self._published is not None:
            self._published.notify_all()
        self._publication = None


class StagedBindings(NamespaceBindings):
    """The private bindings of a transaction, and the calls that made them.

    A commit repeats the calls if others have bound prefixes meanwhile. Only that gives
    the result of two binds after each other: the end result does not tell which prefix
    a call asked for.
    """

    # The number of calls after which equal ones share one record for the first time.
    _FIRST_LIMIT = 256

    def __init__(self, owner):
        super().__init__(owner)
        self.base = owner.revision
        # bounded: a record for each different call and a reference for each call. An equal
        # call cannot be left out: it can have another effect after the calls in between.
        self._calls = []
        self._managed_by = None  # The thread whose manager notes the call itself.
        self._limit = self._FIRST_LIMIT

    def bind(self, prefix, namespace, override=True):
        """Note a bind that did not come through this graph's manager.

        RDFLib's own manager has then chosen the prefix. If it was taken, that was on purpose.
        """
        prefix, namespace = str(prefix), URIRef(namespace)
        replace = self._namespaces.get(prefix) not in (None, namespace)
        super().bind(prefix, namespace, override)
        if self._managed_by != get_ident():
            self.record((prefix, namespace, override, replace))

    def record(self, call):
        self._calls.append(call)
        if len(self._calls) > self._limit:
            records = {}
            self._calls = [records.setdefault(call, call) for call in self._calls]
            self._limit = 2 * len(self._calls)

    def replay(self, target):
        """Repeat the calls on `target`, which no other thread knows."""
        manager = target.manager(SimpleNamespace(store=target))
        for call in tuple(self._calls):
            if isinstance(call, _InitialSet):
                if call.is_missing():
                    target._bind_set(call.names)
            else:
                manager.bind(*call)

    def manager(self, graph, names="none"):
        return _StagedManager(graph, names)

    def _bind_set(self, names, graph=None):
        super()._bind_set(names)
        self.record(_InitialSet(names, getattr(graph, "_first_use_of", None)))

    def _take(self, staged, maps):
        super()._take(staged, maps)
        for call in staged._calls:
            self.record(call)


class _InitialSet:
    """The set that a parse bound for the first use of the graph `target`.

    Another graph that a caller made on the store of a transaction has no target.
    """

    __slots__ = ("names", "target")

    def __init__(self, names, target):
        self.names, self.target = names, target

    def is_missing(self):
        """Whether `target` has not been used for the first time meanwhile."""
        return self.target is None or self.target.__dict__[_MANAGER] is None


class _Manager(NamespaceManager):
    """RDFLib's manager, but a prefix that it makes up never replaces a given one.

    RDFLib looks for a prefix, and binds `ns1` if there is none. Another thread can give the
    prefix in between, and `ns1` would then take its place.

    A store of a caller with names of its own decides about them itself. It gets RDFLib's
    calls in RDFLib's order, and keeps this gap.
    """

    def compute_qname(self, uri, generate=True):
        known = self._NamespaceManager__cache
        if uri in known:
            return known[uri]
        if self._leaves_names_to_store():
            return super().compute_qname(uri, generate)
        try:
            return super().compute_qname(uri, False)
        except KeyError:
            if not generate:
                raise
        namespace = split_uri(uri)[0]
        namespaces = self._NamespaceManager__strie[namespace]
        namespace = URIRef(get_longest_namespace(namespaces, uri) or namespace)
        known[uri] = self._make_up(namespace), namespace, uri[len(namespace) :]
        return known[uri]

    def compute_qname_strict(self, uri, generate=True):
        """RDFLib splits an IRI again if XML does not allow the local name."""
        if self._leaves_names_to_store():
            return super().compute_qname_strict(uri, generate)
        try:
            return super().compute_qname_strict(uri, False)
        except KeyError:
            if not generate:
                raise
        self.compute_qname(uri)  # As RDFLib, which also binds a prefix for the first split.
        try:
            return super().compute_qname_strict(uri, False)
        except KeyError:
            namespace, name = split_uri(uri, NAME_START_CATEGORIES)
        namespace = URIRef(namespace)
        known = self._NamespaceManager__cache_strict
        known[uri] = self._make_up(namespace), namespace, name
        return known[uri]

    def _leaves_names_to_store(self):
        """Whether the store has names of its own. The prefixes of a commit are then there."""
        own = self.store._has_own_names()
        if own:
            self.store._namespaces.wait_for_commit()
        return own

    def _make_up(self, namespace):
        prefix = self.store._namespaces.make_up(namespace)
        # Changes no prefix: it tells RDFLib's index and a transaction about this one.
        self.bind(prefix, namespace, override=False)
        return prefix


class _StagedManager(_Manager):
    """RDFLib's manager for the graph of a transaction: it notes the calls."""

    def bind(self, prefix, namespace, override=True, replace=False):
        namespace, bindings = str(namespace), self.store._namespaces
        bindings._managed_by = get_ident()
        try:
            super().bind(prefix, namespace, override, replace)
        finally:
            bindings._managed_by = None
        bindings.record((prefix, namespace, override, replace))


@cache
def _initial_maps(names):
    """The two maps that RDFLib's manager gives an empty store for a named set."""
    # bounded: one entry for each of RDFLib's few namespace sets, each some 30 prefixes.
    bound = NamespaceBindings()
    NamespaceManager(SimpleNamespace(store=bound), names)
    return bound._snapshot_maps()
