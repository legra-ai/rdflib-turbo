"""Which parser reads a document: a native one, or one registered with RDFLib."""

from contextlib import contextmanager
from typing import Any, Final, NamedTuple

from rdflib import plugin
from rdflib.parser import InputSource, Parser
from rdflib.util import guess_format

_HEXTUPLES: Final = ("rdflib.plugins.parsers.hext", "HextuplesParser")


class Reader(NamedTuple):
    """The native format or the registered parser class for one format name."""

    native: str | None
    parser: type[Parser] | None = None

    @classmethod
    def named(cls, name: str) -> "Reader | None":
        """The reader of a format name or media type, or ``None`` without one."""
        # The registry itself, because plugin.get() imports the parser that it finds.
        entry = plugin._plugins.get((name, Parser))
        if entry is None:
            return _ALIASES.get(name)
        # A plugin of an installed package has an entry point instead of a module path.
        native = _NATIVE.get(
            (getattr(entry, "module_path", None), getattr(entry, "class_name", None))
        )
        return cls(None, plugin.get(name, Parser)) if native is None else native

    @classmethod
    def of(cls, name: str | None, source: InputSource) -> "Reader":
        """The reader that RDFLib's ``Graph.parse`` would choose for a source."""
        if name is None:
            name = source.content_type
        if name is None:
            path = getattr(getattr(source, "file", None), "name", None)
            name = (guess_format(path) if path and isinstance(path, str) else None) or "turtle"
        reader = cls.named(name)
        if reader is None:
            # A server may send RDF with a media type that nobody registered.
            guessed = guess_format(str(source))
            reader = None if guessed is None else cls.named(guessed)
            if reader is None:
                # Raises RDFLib's PluginException, naming the format.
                return cls(None, plugin.get(guessed or name, Parser))
        return reader

    def parse(self, source: InputSource, sink: Any, options: dict[str, Any]) -> None:
        """Let the registered parser add the statements of a source to a staged graph."""
        parser = self.parser
        hextuples = (parser.__module__, parser.__name__) == _HEXTUPLES
        with batched(sink.store), _default_graph_kept(sink.store, hextuples):
            parser().parse(source, sink, **options)


# RDFLib's own parsers that have a native counterpart, by module and class name.
# Media types and aliases such as `nt11` name these same parsers in its registry.
_NATIVE: Final = {
    ("rdflib.plugins.parsers.jsonld", "JsonLDParser"): Reader("json-ld"),
    ("rdflib.plugins.parsers.notation3", "N3Parser"): Reader("n3"),
    ("rdflib.plugins.parsers.notation3", "TurtleParser"): Reader("turtle"),
    ("rdflib.plugins.parsers.nquads", "NQuadsParser"): Reader("nquads"),
    ("rdflib.plugins.parsers.ntriples", "NTParser"): Reader("nt"),
    ("rdflib.plugins.parsers.rdfxml", "RDFXMLParser"): Reader("xml"),
    ("rdflib.plugins.parsers.trig", "TrigParser"): Reader("trig"),
}
# Names that only this package has.
_ALIASES: Final = {
    "jsonld": Reader("json-ld"),
    "nq": Reader("nquads"),
    "rdfxml": Reader("xml"),
}


@contextmanager
def _default_graph_kept(store, needed):
    """RDFLib's HexTuples parser empties the default graph before it reads."""
    if not needed:
        yield
        return
    store.remove_graph = lambda graph: None
    try:
        yield
    finally:
        del store.remove_graph


class _RowBatch:
    """A native transaction that inserts single rows many at a time.

    Each call is a visit to the thread that owns the transaction. Every other use
    of the transaction first inserts the rows held back, so it sees all of them.
    """

    # bounded: the rows that one call inserts.
    SIZE: Final = 1024

    def __init__(self, native):
        self._transaction = native
        self._rows = []

    def insert_terms(self, *row):
        self._rows.append(row)
        if len(self._rows) >= self.SIZE:
            self.flush()

    def flush(self):
        if self._rows:
            rows, self._rows = self._rows, []
            self._transaction.insert_rows(rows)

    def rollback(self):
        self._rows.clear()
        self._transaction.rollback()

    def __getattr__(self, name):
        self.flush()
        return getattr(self._transaction, name)


@contextmanager
def batched(store):
    """Insert the rows that a Python parser adds to a staged store in batches."""
    owner = store.backend
    native = owner._native
    if isinstance(native, _RowBatch):
        yield
        return
    batch = owner._native = _RowBatch(native)
    try:
        yield
        batch.flush()
    finally:
        owner._native = native
