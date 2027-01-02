"""RDFLib's Python facade over one exact-term native Store or transaction.

RDFLib supplies terms, namespace management and parser/serializer boundaries.
Its in-memory stores never execute here. Its SPARQL evaluator does so only for prepared
queries that the native engine cannot translate (ADR 0046), and on graphs with N3
formulas (ADR 0094).
"""

import json
from contextlib import contextmanager

from rdflib import BNode, URIRef, Variable
from rdflib.graph import DATASET_DEFAULT_GRAPH_ID
from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph
from rdflib.namespace import NamespaceManager
from rdflib.parser import create_input_source
from rdflib.store import Store as ReferenceStore
from rdflib.util import from_n3

from ._canonical import GraphCanonicalization
from ._conformance import _UNSET, _options
from ._formulas import (
    FormulaCopy,
    FormulaDocument,
    FormulaGraphError,
    FormulaOwner,
    MemoryView,
    holds_formulas,
    move_to_memory,
)
from ._functions import evaluates_in_rdflib, registered, update_in_rdflib
from ._ignored import log_ignored, tell_ignored
from ._inference import GraphInference, _change_rows
from ._namespaces import NamespaceBindings, StagedBindings
from ._native import FormulaDocumentError, NativeStore
from ._operations import _encode, _term
from ._output import DEFAULT_OUTPUT, InferenceOutput
from ._ownership import GraphOwnership
from ._parsers import Journal, Reader
from ._parsing import (
    TRIX_FORMATS,
    XML_FORMATS,
    JsonLdOptions,
    as_file,
    bytes_encoding,
    document_base,
    given_bytes,
)
from ._pickling import (
    PickledDataset,
    PickledGraph,
    dataset_settings,
    initial_names,
    restore_dataset,
)
from ._prepared import UnsupportedPrepared, snapshot
from ._reads import (
    _INPUT_TERMS,
    _TERM_FACTORIES,
    FormulaTerm,
    ProjectedReads,
    context_names,
    encode,
    encode_graph,
    has_formula_term,
    physical_rows,
    union_rows,
)
from ._results import Result
from ._serialization import DatasetSerialization, GraphSerialization
from ._service import ServiceError, Services, prepared_text, refuse_changed_algebra
from ._update import SteppedUpdate
from ._validation import GraphValidation
from .store import Store, Transaction


class RDFLibStore(ReferenceStore):
    """Context-aware RDFLib Store contract backed by native storage.

    Formulas and variables move its owner to RDFLib's Memory store (ADR 0094).
    """

    context_aware = True
    graph_aware = True
    transaction_aware = True
    formula_aware = True

    def __init__(
        self,
        backend=None,
        *,
        default_identifier=DATASET_DEFAULT_GRAPH_ID,
        namespaces=None,
        conformance=_UNSET,
    ):
        super().__init__()
        if backend is not None and not isinstance(backend, (Store, Transaction, FormulaOwner)):
            raise TypeError("Native Store or Transaction required")
        if backend is None:
            backend = Store(**_options(conformance))
        else:
            backend._require_conformance(conformance)
        self.backend = backend
        self.default_identifier = default_identifier
        if namespaces is None:
            if not hasattr(self.backend, "_rdflib_namespaces"):
                self.backend._rdflib_namespaces = NamespaceBindings()
            namespaces = self.backend._rdflib_namespaces
        else:
            if not isinstance(namespaces, StagedBindings):  # That is a copy already.
                namespaces = NamespaceBindings(namespaces)
            self.backend._rdflib_namespaces = namespaces
        self._namespaces = namespaces

    def __getstate__(self):
        return {
            name: self.__dict__[name] for name in ("backend", "default_identifier", "_namespaces")
        }

    def __setstate__(self, state):
        super().__init__()
        self.__dict__.update(state)

    def _graph(self, context):
        if context is None:
            return None
        identifier = context.identifier if hasattr(context, "identifier") else context
        return "" if identifier == self.default_identifier else json.dumps(_encode(identifier))

    def _pattern(self, triple, context):
        return json.dumps([*map(_encode, triple), self._graph(context)])

    def add(self, triple, context, quoted=False):
        if context is None:
            raise ValueError("Graph context is required")
        if not quoted:
            try:
                self.backend._native.insert_terms(*map(encode, triple), encode_graph(self, context))
                return
            except (FormulaTerm, FormulaGraphError):
                # RDFLib's Memory takes the statement. Nothing was inserted here.
                pass
        move_to_memory(self)
        MemoryView(self).add(triple, context, quoted)

    def remove(self, triple, context=None):
        try:
            self.backend._native.remove_pattern(self._pattern(triple, context))
        except FormulaGraphError:
            MemoryView(self).remove(triple, context)
        except TypeError:
            # No native row has a formula or a variable, so there is nothing to remove.
            if not has_formula_term(triple):
                raise

    def triples(self, triple_pattern, context=None):
        if isinstance(self.backend, Store):
            for triple, cursor in union_rows(self, triple_pattern, context):
                yield (
                    triple,
                    (
                        Graph(store=self, identifier=identifier, bind_namespaces="none")
                        for identifier in context_names(self, cursor)
                    ),
                )
            return
        if isinstance(self.backend, FormulaOwner):
            yield from MemoryView(self).triples(triple_pattern, context)
            return
        if has_formula_term(triple_pattern):
            return
        rows = json.loads(
            self.backend._native.match_context_quads(self._pattern(triple_pattern, context))
        )
        grouped = {}
        for s, p, o, g in rows:
            triple = (_term(s), _term(p), _term(o))
            identifier = self.default_identifier if g is None else _term(g)
            grouped.setdefault(triple, []).append(identifier)
        for triple, contexts in grouped.items():
            yield (
                triple,
                (
                    Graph(store=self, identifier=identifier, bind_namespaces="none")
                    for identifier in contexts
                ),
            )

    def __len__(self, context=None):
        if isinstance(self.backend, FormulaOwner):
            return MemoryView(self).count(context)
        if context is None:
            return self.backend._native.count_pattern("[null,null,null,null]")
        return self.backend._native.graph_len(encode_graph(self, context))

    def contexts(self, triple=None):
        if isinstance(self.backend, FormulaOwner):
            yield from MemoryView(self).contexts(triple)
            return
        if triple is not None:
            identifiers = {context for _, contexts in self.triples(triple) for context in contexts}
        else:
            identifiers = {
                from_n3(value) for value in json.loads(self.backend._native.named_graphs())
            }
            if len(self.default_graph()):
                identifiers.add(self.default_identifier)
        yield from identifiers

    def default_graph(self):
        return Graph(store=self, identifier=self.default_identifier)

    def add_graph(self, graph):
        if isinstance(self.backend, FormulaOwner):
            MemoryView(self).add_graph(graph)
        elif (
            graph.identifier != self.default_identifier
            and not self.backend._native.contains_named_graph(encode(graph.identifier))
        ):
            self.backend._native.change_graph(self._graph(graph), False)

    def remove_graph(self, graph):
        if isinstance(self.backend, FormulaOwner):
            MemoryView(self).remove_graph(graph)
            return
        name = self._graph(graph)
        if name:
            self.backend._native.change_graph(name, True)
        else:
            self.remove((None, None, None), graph)

    def bind(self, prefix, namespace, override=True):
        self._namespaces.bind(prefix, namespace, override)

    def _has_own_names(self):
        """Whether a caller has put something in the place of a method for prefixes."""
        own, kind = self.__dict__, type(self)
        return (
            "bind" in own
            or "prefix" in own
            or "namespace" in own
            or (kind.bind, kind.prefix, kind.namespace) != _NAME_METHODS
        )

    def prefix(self, namespace):
        return self._namespaces.prefix(namespace)

    def namespace(self, prefix):
        return self._namespaces.namespace(prefix)

    def namespaces(self):
        yield from self._namespaces.items()

    def _query_source(self, source, initNs, kwargs):
        if not isinstance(source, str):
            raise TypeError("Native SPARQL currently requires a query string")
        if kwargs:
            raise TypeError(f"Unsupported native query options: {sorted(kwargs)}")
        return (
            "\n".join(f"PREFIX {prefix}: <{uri}>" for prefix, uri in initNs.items()) + "\n" + source
        )

    def query(
        self,
        query,
        initNs,
        initBindings,
        queryGraph,
        *,
        _dataset_context=False,
        _source_graph=None,
        conformance=_UNSET,
        **kwargs,
    ):
        try:
            self.backend._require_conformance(conformance)
            union = queryGraph == "__UNION__"
            graph = None if union else "" if queryGraph is None else self._graph(queryGraph)
            bindings = json.dumps(
                {str(Variable(name)): _encode(term) for name, term in initBindings.items()}
            )
            prepared, text = False, None
            if type(query) is not str:
                from rdflib.plugins.sparql.sparql import Query

                prepared = isinstance(query, Query)
            if prepared:
                from ._formula_sparql import asks_a_service

                if kwargs:
                    raise TypeError(f"Unsupported native query options: {sorted(kwargs)}")
                text = prepared_text(query)
                if text is None or not asks_a_service(query.algebra):
                    text, source = None, snapshot(query, dataset_context=_dataset_context)
            else:
                source = self._query_source(query, initNs, kwargs)
        except UnsupportedPrepared:
            # Nothing has been evaluated yet, so this is the only evaluation.
            if _source_graph is None and not query.algebra.datasetClause:
                # A graph class of RDFLib asks. It now evaluates the query itself.
                raise
            source = None
        except BaseException:
            self._roll_back()
            raise
        scope, foreign = (bindings, graph, union), _source_graph is None
        if text is not None:
            kind, payload = self._answer(text, scope, foreign, query)
        elif source is None:
            return self._query_in_rdflib(query, initBindings, queryGraph, _source_graph)
        elif prepared:
            kind, payload = self.backend._native.query_prepared(source, graph, union, bindings)
        elif union:
            kind, payload = self.backend._native.query(source, True, bindings, registered())
        else:
            kind, payload = self.backend._native.query_graph(source, graph, bindings, registered())
        if kind == "SERVICE":
            # Nothing has been evaluated yet: the engine only parsed the query.
            kind, payload = self._answer(source, scope, foreign)
        result = Result(kind)
        result.conformance = self.backend.conformance
        if kind == "ASK":
            result.askAnswer = json.loads(payload)
        elif kind == "SELECT":
            value = json.loads(payload)
            result.vars = [Variable(name) for name in value["variables"]]
            result.bindings = [
                {Variable(name): _term(term) for name, term in row.items()} for row in value["rows"]
            ]
        else:
            # A requested graph result is newly owned output, never a copy of input storage.
            result.graph = Graph._from_result(payload)
            if kind == "DESCRIBE":
                # Binding those of a new graph again costs more than a small query.
                known = dict(result.graph.namespaces())
                for prefix, namespace in self.namespaces():
                    if known.get(prefix) != namespace:
                        result.graph.bind(prefix, namespace)
        return result

    def _roll_back(self):
        if isinstance(self.backend, Transaction):
            self.backend._native.rollback()

    def _answer(self, source, scope, foreign, prepared=None):
        """The kind and output of a query with SERVICE."""
        try:
            try:
                if prepared is not None:
                    refuse_changed_algebra(prepared, source)
                services = Services.of(self.backend, source, scope).ask()
            except NotImplementedError as error:
                if foreign:
                    # A graph class of RDFLib would evaluate the query itself, and ask again.
                    raise ServiceError(str(error)) from error
                raise
        except BaseException:
            self._roll_back()
            raise
        return services.query()

    def _query_in_rdflib(self, query, bindings, name, graph):
        """Evaluate a prepared query, of which nothing has been evaluated yet, in RDFLib."""
        from ._formula_sparql import evaluate_prepared

        if graph is None:
            # A graph class of RDFLib asks, and would open the addresses in FROM itself.
            union = name == "__UNION__"
            if union or name in (None, self.default_identifier):
                graph = RDFLibDataset(store=self, default_union=union)
            else:
                graph = RDFLibGraph(self, name, bind_namespaces="none")
        result = evaluate_prepared(graph, query, bindings)
        result.conformance = self.backend.conformance
        if result.graph is not None:
            # A graph of ours, with RDFLib's statements and prefixes.
            output = Graph(conformance=result.conformance.requested)
            for prefix, namespace in result.graph.namespaces():
                output.bind(prefix, namespace)
            output += result.graph
            result.graph = output
        return result

    def update(
        self,
        update,
        initNs,
        initBindings,
        queryGraph,
        *,
        _dataset_context=False,
        _owner=None,
        conformance=_UNSET,
        **kwargs,
    ):
        try:
            self.backend._require_conformance(conformance)
            source = self._query_source(update, initNs, kwargs)
            bindings = json.dumps(
                {str(Variable(name)): _encode(term) for name, term in initBindings.items()}
            )
            graph = (
                None if _dataset_context or queryGraph == "__UNION__" else self._graph(queryGraph)
            )
            scope = graph, queryGraph == "__UNION__"
        except BaseException:
            self._roll_back()
            raise
        needs = self.backend._native.update(source, bindings, *scope, registered())
        if needs is None:
            return
        try:
            if _owner is None:
                raise NotImplementedError("LOAD and SERVICE need the graph: use Graph.update()")
            SteppedUpdate(source, bindings, scope, needs).run(_owner, Graph)
        except BaseException:
            self._roll_back()
            raise

    def commit(self):
        raise RuntimeError("Use Graph.transaction() or StoreDataset.transaction() scoped context")

    def rollback(self):
        raise RuntimeError("Use Graph.transaction() or StoreDataset.transaction() scoped context")

    def close(self, commit_pending_transaction=False):
        if commit_pending_transaction:
            raise ValueError("Close cannot commit a scoped transaction")
        if isinstance(self.backend, Transaction):
            raise RuntimeError("Close the enclosing transaction context")
        self.backend.close()


_NAME_METHODS = RDFLibStore.bind, RDFLibStore.prefix, RDFLibStore.namespace


class Graph(
    PickledGraph,
    GraphOwnership,
    GraphCanonicalization,
    GraphInference,
    GraphValidation,
    GraphSerialization,
    ProjectedReads,
    RDFLibGraph,
):
    """RDFLib Graph facade with exact-term native storage and native SPARQL."""

    _turbo_native_graph = True

    @classmethod
    def _from_result(cls, native):
        """Own the statements of a CONSTRUCT or DESCRIBE, which are in the default graph."""
        name = BNode()
        return cls(RDFLibStore(Store._from_native(native), default_identifier=name), name)

    def __init__(
        self,
        store="default",
        identifier=None,
        namespace_manager=None,
        base=None,
        bind_namespaces="rdflib",
        *,
        conformance=_UNSET,
    ):
        identifier = (
            BNode()
            if identifier is None
            else identifier
            if isinstance(identifier, (URIRef, BNode))
            else URIRef(identifier)
        )
        if isinstance(store, str) and store in {"default", "Memory"}:
            store = RDFLibStore(default_identifier=identifier, conformance=conformance)
        elif isinstance(store, (Store, Transaction, FormulaOwner)):
            store = RDFLibStore(store, conformance=conformance)
        elif not isinstance(store, RDFLibStore):
            raise TypeError("Graph requires a native RDFLibStore, Store or Transaction")
        else:
            store.backend._require_conformance(conformance)
        super().__init__(
            store=store,
            identifier=identifier,
            namespace_manager=namespace_manager,
            base=base,
            bind_namespaces=bind_namespaces,
        )

    def query(
        self,
        query_object,
        processor="sparql",
        result="sparql",
        initNs=None,
        initBindings=None,
        use_store_provided=True,
        conformance=_UNSET,
        **kwargs,
    ):
        if evaluates_in_rdflib(self, query_object, processor, initNs):
            self.store.backend._require_conformance(conformance)
            if processor == "sparql":
                # RDFLib's engine takes a while to load, and few graphs need it.
                from ._formula_sparql import RESULT, LocalQueryProcessor

                processor = LocalQueryProcessor(self)
                if result == "sparql":
                    result = RESULT
            return RDFLibGraph.query(
                self, query_object, processor, result, initNs, initBindings, False, **kwargs
            )
        self.store.backend._require_conformance(conformance)
        if processor != "sparql" or result != "sparql" or not use_store_provided:
            raise ValueError("Graph only supports its native SPARQL processor")
        return self.store.query(
            query_object,
            dict(self.namespaces()) if initNs is None else initNs,
            {} if initBindings is None else initBindings,
            self.identifier,
            _source_graph=self,
            **kwargs,
        )

    def update(
        self,
        update_object,
        processor="sparql",
        initNs=None,
        initBindings=None,
        use_store_provided=True,
        conformance=_UNSET,
        **kwargs,
    ):
        if evaluates_in_rdflib(self, update_object, processor, initNs):
            self.store.backend._require_conformance(conformance)
            return update_in_rdflib(self, update_object, processor, initNs, initBindings, **kwargs)
        try:
            self.store.backend._require_conformance(conformance)
            if processor != "sparql" or not use_store_provided:
                raise ValueError("Graph only supports its native SPARQL processor")
            return self.store.update(
                update_object,
                dict(self.namespaces()) if initNs is None else initNs,
                {} if initBindings is None else initBindings,
                self.identifier,
                _owner=self,
                **kwargs,
            )
        except BaseException:
            if isinstance(self.store.backend, Transaction):
                self.store.backend._native.rollback()
            raise

    def parse(
        self, source=None, publicID=None, format=None, location=None, file=None, data=None, **args
    ):
        if isinstance(self, Graph) and (type(self) is not Graph or "add" in self.__dict__):
            # A caller-defined sink owns insertion callbacks and their ordering.
            # Parsing through a new base Graph would bypass that actual owner.
            try:
                if format in XML_FORMATS or format in TRIX_FORMATS:
                    source, data = as_file(source, data)
                return RDFLibGraph.parse(
                    self, source, publicID, format, location, file, data, **args
                )
            except BaseException:
                if isinstance(self.store.backend, Transaction):
                    self.store.backend._native.rollback()
                raise
        if isinstance(self.store.backend, Transaction):
            try:
                if format in TRIX_FORMATS:
                    source, data = as_file(source, data)
                input_source = create_input_source(
                    source=source,
                    publicID=publicID,
                    location=location,
                    file=file,
                    data=data,
                    format=format,
                )
                try:
                    reader = Reader.of(format, input_source).with_options(args.keys())
                    if reader.native is None:
                        with self._sink() as sink:
                            reader.parse(input_source, sink, args)
                        return self
                    options = JsonLdOptions(reader.native, args)
                    # RDFLib's Turtle/TriG parser accesses the manager while
                    # resolving its base, even when the document has no prefixes.
                    if options.format in {"turtle", "trig"}:
                        self.namespace_manager  # Binds the initial set.
                    ignored = options.parse_plugin(input_source, self)
                    if ignored is not None:
                        tell_ignored(self, ignored)
                        return self
                    document = given_bytes(source, data) if options.is_xml else None
                    encoding = None
                    if document is None:
                        stream = input_source.getCharacterStream() or input_source.getByteStream()
                        document = stream.read()
                        if isinstance(document, bytes):
                            if options.is_xml:
                                encoding = input_source.getEncoding()
                            else:
                                document = document.decode(
                                    bytes_encoding(input_source) if options.is_jsonld else "utf-8"
                                )
                    ignored = options.parse_remote_contexts(document, input_source, self)
                    if ignored is not None:
                        tell_ignored(self, ignored)
                        return self
                    base = options.base or document_base(
                        input_source, options.format, document, self.base
                    )
                    try:
                        found = self.store.backend._native.load_graph(
                            document,
                            options.format,
                            base,
                            "" if isinstance(self, StoreDataset) else self.store._graph(self),
                            encoding,
                        )
                    except FormulaDocumentError:
                        # Inside another document, moving this graph would lose the rest.
                        if getattr(self, "_target", None) is None:
                            raise FormulaGraphError("An explicit transaction") from None
                        raise FormulaDocument(document, base) from None
                    prefixes, ignored = json.loads(found)
                    if prefixes:
                        self.namespace_manager  # Binds the initial set.
                    # RDFLib's RDF/XML parser keeps the prefix that a namespace has;
                    # its other parsers take the one of the document.
                    override = not options.is_xml
                    for prefix, namespace in prefixes:
                        self.bind(prefix, URIRef(namespace), override=override)
                finally:
                    if input_source.auto_close:
                        input_source.close()
            except BaseException:
                self.store.backend._native.rollback()
                raise
            tell_ignored(self, ignored)
        else:
            ignored = []
            try:
                with self._staged() as graph:
                    # Logged after the commit, when a handler may use this graph.
                    graph._ignored = ignored
                    graph._target = self
                    graph.parse(source, publicID, format, location, file, data, **args)
            except FormulaDocument as document:
                document.add_to(self.default_graph if isinstance(self, StoreDataset) else self)
            else:
                log_ignored(ignored)
        return self

    @contextmanager
    def _staged(self):
        """A place that takes documents, and gives them to this graph in one step."""
        # Dataset parsing uses its default Graph's policy, independently
        # of a manager assigned to the Dataset itself.
        target = self.default_graph if isinstance(self, StoreDataset) else self
        with self._document() if holds_formulas(self) else self.transaction() as graph:
            # Keep initialization lazy in the stage so line formats do not
            # publish extra bindings.
            if target.__dict__["_Graph__namespace_manager"] is None:
                graph.namespace_manager = None
                graph._bind_namespaces = target._bind_namespaces
                graph._first_use_of = target
            yield graph

    @contextmanager
    def _sink(self):
        """The graph for a registered parser, which may also read it and remove from it."""
        target = getattr(self, "_target", None)
        if target is None:
            yield self
        elif holds_formulas(target):
            with target._recorded(self.store._namespaces) as sink:
                yield sink
        else:
            self._target = None
            try:
                yield self
            except FormulaGraphError:
                raise FormulaGraphError("A registered parser, for a graph without them,") from None
            finally:
                self._target = target

    @contextmanager
    def _recorded(self, namespaces):
        """This graph with formulas, with other prefixes, and unchanged after an error.

        RDFLib's Memory has no transactions. A journal undoes what was done.
        """
        store = RDFLibStore(self.store.backend, default_identifier=self.store.default_identifier)
        store._namespaces = namespaces
        if isinstance(self, StoreDataset):
            graph = StoreDataset._from_store(
                store,
                default_union=self.default_union,
                default_graph_base=self.default_graph.base,
            )
        else:
            graph = Graph(store, self.identifier, base=self.base, bind_namespaces="none")
        with Journal(store, self.store):
            yield graph

    @contextmanager
    def _atomic(self):
        """This graph with formulas, for several changes that all happen or none."""
        owner = self.store._namespaces
        staged = owner.stage()
        try:
            with self._recorded(staged) as graph:
                yield graph
                owner.reserve(staged)
            owner.publish(staged)
        finally:
            owner.release(staged)

    @contextmanager
    def _document(self):
        """A place to read a document in full before it joins formulas in a Memory."""
        owner = self.store._namespaces
        staged = owner.stage()
        store = RDFLibStore(
            Store(conformance=self.conformance.requested),
            default_identifier=self.store.default_identifier,
            namespaces=staged,
        )
        if isinstance(self, StoreDataset):
            place = StoreDataset._from_store(store, default_graph_base=self.default_graph.base)
        else:
            place = Graph(store, self.identifier, base=self.base, bind_namespaces="none")
        with place.transaction() as graph:
            yield graph
        FormulaCopy(self.store).store(store)
        owner.take(staged)

    @contextmanager
    def transaction(self):
        if isinstance(self.store.backend, Transaction):
            raise RuntimeError("Nested transactions are unsupported")
        owner = self.store._namespaces
        staged = owner.stage()
        try:
            with self.store.backend.transaction() as transaction:
                store = RDFLibStore(
                    transaction,
                    default_identifier=self.store.default_identifier,
                    namespaces=staged,
                )
                yield Graph(
                    store=store, identifier=self.identifier, base=self.base, bind_namespaces="none"
                )
                owner.reserve(staged)
            owner.publish(staged)
        finally:
            owner.release(staged)


class StoreDataset(
    PickledDataset,
    GraphOwnership,
    GraphCanonicalization,
    GraphInference,
    GraphValidation,
    DatasetSerialization,
    RDFLibDataset,
):
    """RDFLib Dataset over the transactional native store."""

    _turbo_native_graph = True

    def __init__(
        self, store="default", default_union=False, default_graph_base=None, *, conformance=_UNSET
    ):
        if isinstance(store, str) and store in {"default", "Memory"}:
            store = RDFLibStore(conformance=conformance)
        elif isinstance(store, (Store, Transaction, FormulaOwner)):
            store = RDFLibStore(store, conformance=conformance)
        elif not isinstance(store, RDFLibStore):
            raise TypeError("StoreDataset requires native storage")
        else:
            store.backend._require_conformance(conformance)
        super().__init__(
            store=store, default_union=default_union, default_graph_base=default_graph_base
        )
        self.default_graph = Graph(
            store=self.store, identifier=DATASET_DEFAULT_GRAPH_ID, base=default_graph_base
        )

    @classmethod
    def _from_store(cls, store, *, default_union=False, default_graph_base=None):
        """Wrap an existing native owner without injecting new namespace bindings."""
        result = cls(
            store=store, default_union=default_union, default_graph_base=default_graph_base
        )
        manager = result.store._namespaces.manager(result)
        result.namespace_manager = manager
        result.default_graph.namespace_manager = manager
        return result

    @classmethod
    def from_rdflib(cls, graph, *, conformance="current"):
        """Explicitly copy RDF terms and graph domains into one independent native Store.

        A native input is copied like ``copy()``, without Python RDF transport. A
        Graph of either kind fills the default graph of the returned Dataset.
        """
        if getattr(graph, "_turbo_native_graph", False):
            return cls._from_native_graph(graph, conformance)
        if not isinstance(graph, RDFLibGraph):
            raise TypeError("Expected an RDFLib Graph or Dataset")
        dataset = isinstance(graph, RDFLibDataset)
        if not dataset and graph.context_aware:
            raise NotImplementedError("Convert context-aware graphs to rdflib.Dataset first")

        # Generator bodies defer even iter(graph)/quads()/graphs() until the
        # native factory has resolved the profile and established its writer.
        def records():
            if dataset:
                # SPARQL reads the unnamed graph, so the default graph has to become that one.
                default = graph.default_graph.identifier
                for subject, predicate, obj, context in graph.quads((None,) * 4):
                    yield subject, predicate, obj, None if context == default else context
            else:
                for subject, predicate, obj in graph:
                    yield subject, predicate, obj, None

        def declared_graphs():
            if dataset:
                default = graph.default_graph.identifier
                for context in graph.graphs():
                    if context.identifier != default:
                        yield context.identifier

        native = NativeStore.from_records(
            records(), declared_graphs(), _INPUT_TERMS, conformance=conformance
        )
        store = RDFLibStore(Store._from_native(native), namespaces=graph.namespaces())
        return cls._from_store(
            store,
            default_union=graph.default_union if dataset else False,
            default_graph_base=graph.default_graph.base if dataset else graph.base,
        )

    @classmethod
    def _from_native_graph(cls, graph, conformance):
        """Fork a native scope, placing an ordinary Graph's rows in the default graph."""
        graph.store.backend._require_conformance(conformance)
        if isinstance(graph, RDFLibDataset):
            union, chosen, base, *names = dataset_settings(graph)
            # Only RDFLib, which evaluates the queries if there are formulas, reads the chosen graph.
            if not holds_formulas(graph):
                chosen = DATASET_DEFAULT_GRAPH_ID
            return restore_dataset(cls, graph.copy().store, union, chosen, base, *names)
        native = graph.store.backend._native.fork_graph(
            graph.store._graph(graph), into_default=True
        )
        store = RDFLibStore(Store._from_native(native), namespaces=graph.store._namespaces)
        names = initial_names(graph)
        return restore_dataset(
            cls, store, False, DATASET_DEFAULT_GRAPH_ID, graph.base, names, names
        )

    def infer_delta(
        self,
        *,
        inference="owlrl",
        destination=None,
        axiomatic_triples=False,
        datatype_axioms=False,
        prior_error_messages=None,
        output=DEFAULT_OUTPUT,
        conformance=_UNSET,
    ):
        """Infer atomically and explicitly materialize only newly added quads.

        ``output`` is an ``InferenceOutput``; the default ``ORDINARY`` adds no
        literal-subject statement and nothing the call read.
        """
        backend = self.store.backend
        backend._require_conformance(conformance)
        if isinstance(backend, Transaction):
            raise NotImplementedError("Delta capture requires a committed memory Store")
        source, target, identifier = self._inference_scope(destination)
        namespaces = self.store._namespaces
        staged = namespaces.stage()
        backend._last_inference = None
        changes = backend._native._prepare_inference_changes(
            inference,
            (source, target),
            _TERM_FACTORIES,
            options=(axiomatic_triples, datatype_axioms),
            prior_error_messages=prior_error_messages,
            output=InferenceOutput(output),
        )
        try:
            outcome = changes.outcome
            if outcome.error_messages:
                metadata_view = RDFLibStore(backend)
                metadata_view._namespaces = staged
                Graph(store=metadata_view, identifier=identifier, bind_namespaces="none").bind(
                    "err", "http://www.daml.org/2002/03/agents/agent-ont#"
                )
            # An independent indexed result is deliberately requested by this API.
            # The private OWL path consumes committed fresh-import leases instead.
            native = NativeStore.from_records(
                _change_rows(changes.next_additions),
                (),
                _INPUT_TERMS,
                conformance=self.conformance.requested,
            )
            result = type(self)._from_store(
                RDFLibStore(Store._from_native(native), namespaces=staged.items()),
                default_union=self.default_union,
                default_graph_base=self.default_graph.base,
            )
            # The caller's pending writer applies cleanup, but removals are not
            # public output: consume their identities without restoring RDF terms.
            changes.discard_removals()
            namespaces.reserve(staged)
            changes.accept()
            namespaces.publish(staged)
            backend._last_inference = outcome
            result.store.backend._last_inference = outcome
            return result
        finally:
            namespaces.release(staged)
            changes.close()

    def to_rdflib(self):
        """Explicitly copy complete lexical terms and empty graph domains to RDFLib."""
        result = RDFLibDataset(
            default_union=self.default_union, default_graph_base=self.default_graph.base
        )
        manager = NamespaceManager(result, bind_namespaces="none")
        result.namespace_manager = manager
        result.default_graph.namespace_manager = manager
        for prefix, namespace in self.namespaces():
            result.bind(prefix, namespace, replace=True)
        if holds_formulas(self):
            FormulaCopy(result.store).dataset(self, result)
            return result
        for context in self.graphs():
            target = (
                result.default_graph
                if context.identifier == self.default_graph.identifier
                else result.graph(context.identifier)
            )
            # Each native scoped iterator owns its bounded read batches. Never
            # hydrate the dataset-wide quad grouping just to copy its output.
            for triple in context:
                target.add(triple)
        return result

    def graph(self, identifier=None, base=None):
        return super().graph(identifier, base)

    def __iadd__(self, other):
        if not holds_formulas(self):
            return super().__iadd__(other)
        # RDFLib's INSERT DATA adds triples to a Dataset, which RDFLib's own refuses.
        self.addN((*row, self.default_graph) if len(row) == 3 else row for row in other)
        return self

    def quads(self, quad=None):
        if not isinstance(self.store.backend, Store):
            # RDFLib's Memory has its own reader (ADR 0094).
            # The existing transaction reader includes its uncommitted writes.
            # Committed snapshot cursors must never replace that owner.
            yield from super().quads(quad)
            return
        subject, predicate, obj, context = self._spoc(quad)
        if context is None:
            yield from physical_rows(self.store, (subject, predicate, obj), context)
        else:
            for triple, cursor in union_rows(self.store, (subject, predicate, obj), context):
                for identifier in context_names(self.store, cursor):
                    yield (*triple, identifier)

    def get_context(self, identifier, quoted=False, base=None):
        return Graph(self.store, identifier, self.namespace_manager, base)

    def query(
        self,
        query_object,
        processor="sparql",
        result="sparql",
        initNs=None,
        initBindings=None,
        use_store_provided=True,
        conformance=_UNSET,
        **kwargs,
    ):
        if evaluates_in_rdflib(self, query_object, processor, initNs):
            self.store.backend._require_conformance(conformance)
            if processor == "sparql":
                # RDFLib's engine takes a while to load, and few graphs need it.
                from ._formula_sparql import RESULT, LocalQueryProcessor

                processor = LocalQueryProcessor(self)
                if result == "sparql":
                    result = RESULT
            return RDFLibGraph.query(
                self, query_object, processor, result, initNs, initBindings, False, **kwargs
            )
        self.store.backend._require_conformance(conformance)
        if processor != "sparql" or result != "sparql" or not use_store_provided:
            raise ValueError("StoreDataset only supports its native SPARQL processor")
        return self.store.query(
            query_object,
            dict(self.namespaces()) if initNs is None else initNs,
            {} if initBindings is None else initBindings,
            "__UNION__" if self.default_union else DATASET_DEFAULT_GRAPH_ID,
            _dataset_context=True,
            _source_graph=self,
            **kwargs,
        )

    def update(
        self,
        update_object,
        processor="sparql",
        initNs=None,
        initBindings=None,
        use_store_provided=True,
        conformance=_UNSET,
        **kwargs,
    ):
        if evaluates_in_rdflib(self, update_object, processor, initNs):
            self.store.backend._require_conformance(conformance)
            return update_in_rdflib(self, update_object, processor, initNs, initBindings, **kwargs)
        try:
            self.store.backend._require_conformance(conformance)
            if processor != "sparql" or not use_store_provided:
                raise ValueError("StoreDataset only supports its native SPARQL processor")
            return self.store.update(
                update_object,
                dict(self.namespaces()) if initNs is None else initNs,
                {} if initBindings is None else initBindings,
                "__UNION__" if self.default_union else DATASET_DEFAULT_GRAPH_ID,
                _dataset_context=True,
                _owner=self,
                **kwargs,
            )
        except BaseException:
            if isinstance(self.store.backend, Transaction):
                self.store.backend._native.rollback()
            raise

    parse = Graph.parse
    _document = Graph._document
    _sink = Graph._sink
    _recorded = Graph._recorded
    _atomic = Graph._atomic
    _staged = Graph._staged

    @contextmanager
    def transaction(self):
        if isinstance(self.store.backend, Transaction):
            raise RuntimeError("Nested transactions are unsupported")
        owner = self.store._namespaces
        staged = owner.stage()
        try:
            with self.store.backend.transaction() as transaction:
                store = RDFLibStore(transaction, namespaces=staged)
                yield StoreDataset._from_store(
                    store,
                    default_union=self.default_union,
                    default_graph_base=self.default_graph.base,
                )
                owner.reserve(staged)
            owner.publish(staged)
        finally:
            owner.release(staged)
