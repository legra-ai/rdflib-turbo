"""Start-up import alias: ``import rdflib`` serves rdflib-turbo's graphs (ADR 0081).

The wheel's ``rdflib_turbo_alias.pth`` calls :func:`install` when the
interpreter processes site-packages. This module only imports the standard
library, so start-up stays negligible: rdflib and the native engine load only
when a program actually imports ``rdflib``.

rdflib-turbo extends the real rdflib distribution rather than replacing it:
terms, namespaces, parsers and serializers are rdflib's own. The alias
therefore loads the real ``rdflib`` package under its own name and, once it
has executed, binds the top-level ``rdflib.Graph`` and ``rdflib.Dataset`` to
rdflib-turbo's native classes. Every ``rdflib.<sub>`` module is the real one;
``rdflib.compare`` also gets an overlay, for comparisons of rdflib-turbo's graphs.

The alias is on by default. ``RDFLIB_TURBO_ALIAS=0`` turns it off for this
package and ``TURBO_ALIAS=0`` turns it off for every turbo package. The switch
is read on every lookup, so setting it before the first ``import rdflib`` is
enough, including inside a running process.
"""

from __future__ import annotations

import importlib
import importlib.machinery
import os
import sys

# Typing-only imports: collections.abc alone would double the hook's start-up cost.
TYPE_CHECKING = False
if TYPE_CHECKING:
    from collections.abc import Callable, Mapping, Sequence
    from types import ModuleType

SHARED_SWITCH = "TURBO_ALIAS"
"""Environment variable that turns off the import alias of every turbo package."""

OFF_VALUES = frozenset({"0", "false", "no", "off"})
"""Case-insensitive switch values that turn an alias off; any other value keeps it on."""


class TurboAliasError(ImportError):
    """The aliased import cannot be served: the extended rdflib distribution is missing."""

    def __init__(self, alias: TurboAlias, fullname: str) -> None:
        super().__init__(
            f"{alias.distribution} serves '{fullname}' by extending the real "
            f"{alias.name} distribution, which is not installed. Install {alias.name}, "
            f"or set {alias.switch}=0 (or {SHARED_SWITCH}=0) to turn the alias off.",
            name=fullname,
        )


class TurboAlias:
    """One overlay alias: the upstream package, extended by a turbo overlay module.

    A plain class rather than a dataclass: the hook runs at every interpreter
    start-up, so it imports nothing beyond what ``site`` has already loaded.
    """

    __slots__ = ("distribution", "name", "overlay", "submodules", "switch")

    def __init__(
        self,
        *,
        name: str,
        overlay: str,
        distribution: str,
        switch: str,
        submodules: Mapping[str, str] | None = None,
    ) -> None:
        self.name = name
        self.overlay = overlay
        self.distribution = distribution
        self.switch = switch
        # bounded: the closed set of submodules with an overlay of their own.
        self.submodules = submodules or {}

    def overlay_of(self, fullname: str) -> str | None:
        """The overlay module of the package or of one of its submodules, if it has one."""
        return self.overlay if fullname == self.name else self.submodules.get(fullname)

    def enabled(self, environ: Mapping[str, str]) -> bool:
        """False when this package's switch or the shared switch is off."""
        return not any(
            environ.get(variable, "").strip().lower() in OFF_VALUES
            for variable in (self.switch, SHARED_SWITCH)
        )


class OverlayLoader:
    """Execute the real package, then apply the turbo overlay to that module object."""

    def __init__(self, loader: importlib.machinery.SourceFileLoader, overlay: str) -> None:
        self.loader = loader
        self.overlay = overlay

    def create_module(self, spec: importlib.machinery.ModuleSpec) -> ModuleType | None:
        return self.loader.create_module(spec)

    def exec_module(self, module: ModuleType) -> None:
        self.loader.exec_module(module)
        importlib.import_module(self.overlay).apply(module)

    def __getattr__(self, name: str) -> object:
        # Resource readers, get_source and get_code stay the real loader's.
        return getattr(self.loader, name)


class AliasFinder:
    """A ``sys.meta_path`` finder placed ahead of the path finder."""

    def __init__(self, alias: TurboAlias, environ: Mapping[str, str] = os.environ) -> None:
        self.alias = alias
        self.environ = environ

    def find_spec(
        self,
        fullname: str,
        path: Sequence[str] | None = None,
        target: ModuleType | None = None,
    ) -> importlib.machinery.ModuleSpec | None:
        # Other submodules resolve through the real package's __path__, untouched.
        overlay = self.alias.overlay_of(fullname)
        if overlay is None or not self.alias.enabled(self.environ):
            return None
        spec = importlib.machinery.PathFinder.find_spec(fullname, path)
        if spec is None:
            raise TurboAliasError(self.alias, fullname)
        spec.loader = OverlayLoader(spec.loader, overlay)
        return spec


RDFLIB = TurboAlias(
    name="rdflib",
    overlay="rdflib_turbo._alias",
    distribution="rdflib-turbo",
    switch="RDFLIB_TURBO_ALIAS",
    submodules={"rdflib.compare": "rdflib_turbo._compare"},
)


def install(meta_path: list[object] | None = None) -> AliasFinder:
    """Register the ``rdflib`` alias once, ahead of every other finder."""
    finders = sys.meta_path if meta_path is None else meta_path
    for finder in finders:
        if isinstance(finder, AliasFinder) and finder.alias is RDFLIB:
            return finder
    finder = AliasFinder(RDFLIB)
    finders.insert(0, finder)
    return finder


def _turbo_command(module: str) -> Callable[[], None]:
    """An rdflib command that always runs over rdflib-turbo, whatever the switch says."""

    def command() -> None:
        sys.meta_path.insert(0, AliasFinder(RDFLIB, environ={}))
        importlib.import_module(module).main()

    command.__doc__ = f"``{module}`` with ``rdflib`` served by rdflib-turbo."
    return command


rdfpipe_command = _turbo_command("rdflib.tools.rdfpipe")
sparqlquery_command = _turbo_command("rdflib.tools.sparqlquery")
csv2rdf_command = _turbo_command("rdflib.tools.csv2rdf")
rdf2dot_command = _turbo_command("rdflib.tools.rdf2dot")
rdfs2dot_command = _turbo_command("rdflib.tools.rdfs2dot")
rdfgraphisomorphism_command = _turbo_command("rdflib.tools.graphisomorphism")
