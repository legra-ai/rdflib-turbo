"""Which parser reads a document: a native one, or one registered with RDFLib."""

import re
from collections.abc import Set
from contextlib import contextmanager
from typing import Any, Final, NamedTuple

from rdflib import plugin
from rdflib.graph import QuotedGraph
from rdflib.parser import InputSource, Parser
from rdflib.plugins.parsers.nquads import NQuadsParser
from rdflib.plugins.parsers.ntriples import NTParser, r_wspace
from rdflib.plugins.parsers.patch import RDFPatchParser
from rdflib.util import guess_format

from ._loading import plugin_class
from ._rdf12 import DirectionalLiteral, TripleTerm

_TRIPLE_START: Final = re.compile(r"<<\([ \t]*")
_TRIPLE_END: Final = re.compile(r"[ \t]*\)>>")
_DIRECTION: Final = re.compile(r"--(ltr|rtl)")
_HEXTUPLES: Final = ("rdflib.plugins.parsers.hext", "HextuplesParser")


class Rdf12PatchParser(RDFPatchParser):
    """RDFLib's reader of RDF Patch, with the triple terms and directions of N-Triples 1.2."""

    def object(self, bnode_context=None):
        if not self.peek("<<("):
            return super().object(bnode_context)
        self.eat(_TRIPLE_START)
        subject = self.subject(bnode_context)
        self.eat(r_wspace)
        predicate = self.predicate()
        self.eat(r_wspace)
        term = TripleTerm(subject, predicate, self.object(bnode_context))
        self.eat(_TRIPLE_END)
        return term

    def literal(self):
        literal = super().literal()
        if literal is False or not literal.language or not self.peek("--"):
            return literal
        return DirectionalLiteral(literal, literal.language, self.eat(_DIRECTION).group(1))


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
        return cls(None, plugin_class(name, Parser)) if native is None else native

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
                return cls(None, plugin_class(guessed or name, Parser))
        return reader

    def with_options(self, options: Set[str]) -> "Reader":
        """The reader that knows these options: RDFLib's own for the names of blank nodes.

        A caller shares ``bnode_context`` between documents: its parser reads and fills it.
        """
        parser = _LINE_PARSERS.get(self.native)
        if parser is None or not options or not options <= _LINE_OPTIONS:
            return self
        return Reader(None, parser)

    def parse(self, source: InputSource, sink: Any, options: dict[str, Any], home: Any) -> None:
        """Let the registered parser add the statements of a source to a staged graph.

        A graph with formulas is not staged. The formulas belong to its store, ``home``.
        """
        parser = self.parser
        hextuples = (parser.__module__, parser.__name__) == _HEXTUPLES
        writes = batched(sink.store) if home is None else Journal(sink.store, home)
        with writes, _default_graph_kept(sink.store, hextuples):
            parser().parse(source, sink, **options)


# RDFLib's own parsers that have a native counterpart, by module and class name.
# Media types and aliases such as `nt11` name these same parsers in its registry.
_NATIVE: Final = {
    ("rdflib.plugins.parsers.jsonld", "JsonLDParser"): Reader("json-ld"),
    ("rdflib.plugins.parsers.notation3", "N3Parser"): Reader("n3"),
    ("rdflib.plugins.parsers.notation3", "TurtleParser"): Reader("turtle"),
    ("rdflib.plugins.parsers.nquads", "NQuadsParser"): Reader("nquads"),
    ("rdflib.plugins.parsers.ntriples", "NTParser"): Reader("nt"),
    ("rdflib.plugins.parsers.patch", "RDFPatchParser"): Reader(None, Rdf12PatchParser),
    ("rdflib.plugins.parsers.rdfxml", "RDFXMLParser"): Reader("xml"),
    ("rdflib.plugins.parsers.trig", "TrigParser"): Reader("trig"),
}
_LINE_PARSERS: Final = {"nt": NTParser, "nquads": NQuadsParser}
# bounded: the two options of these parsers.
_LINE_OPTIONS: Final = frozenset({"bnode_context", "skolemize"})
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


class Journal:
    """The changes of a Python parser to a graph with formulas, undone after an error.

    RDFLib's Memory has no transactions, and the parser has to see the statements
    that are there: a document can remove them.
    """

    def __init__(self, store, home):
        self._store = store
        self._home = home
        # bounded: one name for each graph, which Memory keeps anyway.
        self._graphs = self._names()
        # bounded: one entry for each statement that the document changes.
        self._changes = []
        self._add, self._remove = store.add, store.remove
        store.add, store.remove = self.add, self.remove
        store.remove_graph = self.remove_graph

    def _names(self):
        return {getattr(graph, "identifier", graph): graph for graph in self._store.contexts()}

    def __enter__(self):
        return self

    def __exit__(self, error, *_):
        if error is None:
            return
        for change, triple, context in reversed(self._changes):
            if change == "add":
                self._remove(triple, context)
            else:
                self._add(triple, context, isinstance(context, QuotedGraph))
        present = self._names()
        for name in present.keys() - self._graphs.keys():
            type(self._store).remove_graph(self._store, present[name])
        for name in self._graphs.keys() - present.keys():
            self._store.add_graph(self._graphs[name])

    def _at_home(self, term):
        """A formula refers to a store, and the one of the sink is gone after the document."""
        return QuotedGraph(self._home, term.identifier) if isinstance(term, QuotedGraph) else term

    def add(self, triple, context, quoted=False):
        triple, context = tuple(map(self._at_home, triple)), self._at_home(context)
        if not any(True for _ in self._store.triples(triple, context)):
            self._changes.append(("add", triple, context))
        self._add(triple, context, quoted)

    def remove(self, triple, context=None):
        for found, contexts in list(self._store.triples(triple, context)):
            for place in contexts if context is None else (context,):
                self._changes.append(("remove", found, place))
        self._remove(triple, context)

    def remove_graph(self, graph):
        self.remove((None, None, None), graph)
        type(self._store).remove_graph(self._store, graph)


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
