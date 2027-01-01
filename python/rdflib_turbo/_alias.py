"""The overlay the ``rdflib`` import alias applies to the real rdflib package (ADR 0081).

``rdflib.Graph`` and ``rdflib.Dataset`` become the classes below. Constructing
one builds an rdflib-turbo native graph or dataset. Type checks keep rdflib's
meaning: ``isinstance(x, rdflib.Graph)`` holds for every rdflib graph, including
the ordinary graphs that rdflib itself creates (``Graph.cbd``, parsers, query
results), so third-party code that checks types keeps accepting them.
"""

from abc import ABCMeta
from importlib.metadata import version
from types import ModuleType

from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph

from ._loading import load

SWITCH = "RDFLIB_TURBO_ALIAS"
"""The environment variable that turns this overlay off."""

NATIVE_STORE_NAMES = frozenset({"default", "Memory"})
"""rdflib store names that the overlaid classes serve with a native in-memory store."""


class UnsupportedStoreError(TypeError):
    """An ``rdflib.Graph``/``rdflib.Dataset`` store that rdflib-turbo cannot serve natively."""

    def __init__(self, name: str, store: object) -> None:
        super().__init__(
            f"rdflib.{name} is served by rdflib-turbo, which stores graphs natively; "
            f"store={store!r} is not supported. Use rdflib.graph.{name}(store=...) for "
            f"rdflib's own stores, or set {SWITCH}=0 (or TURBO_ALIAS=0) to turn the "
            "alias off."
        )


class OverlayType(ABCMeta):
    """The type of ``rdflib.Graph`` and ``rdflib.Dataset`` under the alias.

    Calling the overlay class builds the rdflib-turbo native class, so
    ``type(rdflib.Graph()) is rdflib_turbo.Graph``. A class written as
    ``class MyGraph(rdflib.Graph)`` derives from the rdflib class the overlay
    replaces, exactly as without the alias: subclasses rely on rdflib's
    internals (pySHACL's ``RdfLibDataGraph`` overrides ``Dataset`` properties),
    which the native classes do not share. Instance and subclass checks answer for the rdflib class the
    overlay replaces, reading the method resolution order directly: the
    overlay is deliberately not a subclass of the native class, so native ABC
    checks never consult it and ``isinstance(ordinary, rdflib_turbo.Graph)``
    stays false.
    """

    overlaid: type
    native_name: str

    @property
    def native(cls) -> type:
        # The overlay can load while a native module is importing rdflib.
        # Resolve its constructor only after that import has completed.
        return getattr(load("rdflib_turbo.graph"), cls.native_name)

    def __new__(mcls, name, bases, namespace, **kwargs):
        if any(isinstance(base, OverlayType) for base in bases):
            real = tuple(base.overlaid if isinstance(base, OverlayType) else base for base in bases)
            return ABCMeta(name, real, namespace, **kwargs)
        return super().__new__(mcls, name, bases, namespace, **kwargs)

    def __call__(cls, *args, **kwargs):
        load("rdflib_turbo.graph")
        from ._formulas import FormulaOwner
        from .graph import RDFLibStore
        from .store import Store, Transaction

        store = args[0] if args else kwargs.get("store", "default")
        if not (isinstance(store, str) and store in NATIVE_STORE_NAMES) and not isinstance(
            store, (Store, Transaction, FormulaOwner, RDFLibStore)
        ):
            raise UnsupportedStoreError(cls.__name__, store)
        return cls.native(*args, **kwargs)

    def __instancecheck__(cls, instance: object) -> bool:
        return cls.overlaid in type(instance).__mro__

    def __subclasscheck__(cls, subclass: type) -> bool:
        return isinstance(subclass, type) and cls.overlaid in subclass.__mro__


class Graph(RDFLibGraph, metaclass=OverlayType):
    """``rdflib.Graph`` under the alias: builds ``rdflib_turbo.Graph``, checks as rdflib's."""

    overlaid = RDFLibGraph
    native_name = "Graph"


class Dataset(RDFLibDataset, metaclass=OverlayType):
    """``rdflib.Dataset`` under the alias: builds ``rdflib_turbo.Dataset``, checks as rdflib's."""

    overlaid = RDFLibDataset
    native_name = "StoreDataset"


# bounded: the closed set of top-level rdflib names the overlay rebinds.
OVERLAID = {"Graph": Graph, "Dataset": Dataset}
"""Top-level rdflib names served by rdflib-turbo; every other name stays rdflib's."""


def apply(module: ModuleType) -> None:
    """Rebind the top-level graph classes of an executed ``rdflib`` package."""
    for name, value in OVERLAID.items():
        setattr(module, name, value)
    module.__turbo__ = True
    module.__turbo_version__ = version("rdflib-turbo")
