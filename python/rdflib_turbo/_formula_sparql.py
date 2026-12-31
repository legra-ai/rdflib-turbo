"""SPARQL as RDFLib evaluates it: on a graph that its Memory holds (ADR 0094), and for
prepared queries that the native engine cannot translate (ADR 0046), and for functions that
need its own expressions or algebra (ADR 0098).

LOAD opens addresses and files, as in RDFLib. FROM and USING do not: they choose
graphs of the dataset, as on a native graph. SERVICE is refused, because RDFLib's
evaluation can join answers to the wrong rows, and never asks a SILENT service.
"""

from collections import OrderedDict, defaultdict
from contextlib import nullcontext
from types import MethodType

from rdflib import BNode, IdentifiedNode, Literal, URIRef, Variable
from rdflib import Graph as RDFLibGraph
from rdflib.graph import Dataset, QuotedGraph
from rdflib.plugins.sparql.algebra import BGP, Join, translateQuery, translateUpdate
from rdflib.plugins.sparql.algebra import Graph as GraphPattern
from rdflib.plugins.sparql.evaluate import evalPart
from rdflib.plugins.sparql.parserutils import CompValue
from rdflib.plugins.sparql.processor import SPARQLProcessor, SPARQLResult, SPARQLUpdateProcessor
from rdflib.plugins.sparql.sparql import QueryContext, Update
from rdflib.plugins.sparql.update import (
    evalAdd,
    evalClear,
    evalCopy,
    evalDeleteData,
    evalDrop,
    evalInsertData,
    evalMove,
    evalUpdate,
)

from ._formulas import holds_formulas
from ._functions import as_native, own_exceptions
from ._load import Load
from ._results import Result
from ._sparql_text import parse_query, parse_update
from .graph import Graph

# The updates without a pattern. RDFLib takes the whole dataset for its default
# graph in them, and so changes the other graphs too.
_ON_GRAPHS = {
    "Add": evalAdd,
    "Clear": evalClear,
    "Copy": evalCopy,
    "DeleteData": evalDeleteData,
    "Drop": evalDrop,
    "InsertData": evalInsertData,
    "Move": evalMove,
}


def asks_a_service(part):
    """Whether a pattern has a SERVICE, at any depth.

    RDFLib evaluates the attributes of a part. A caller can set them, and they hide the
    items with the same names, so both are searched.
    """
    if isinstance(part, CompValue) and part.name == "ServiceGraphPattern":
        return True
    if isinstance(part, dict):
        part = [*dict.values(part), *getattr(part, "__dict__", {}).values()]
    elif not isinstance(part, (list, tuple, set)):
        return False
    return any(map(asks_a_service, part))


def _refuse_services(part):
    if asks_a_service(part):
        raise RuntimeError(
            "SPARQL SERVICE is not supported on a graph with N3 formulas or variables, or with "
            "a raw=True function or CUSTOM_EVALS of RDFLib"
        )


def _own(part):
    """A copy of an algebra for one evaluation, with the changes that a caller made.

    RDFLib keeps the current row in an expression while it evaluates it, so threads that
    share a prepared query would read each other's rows. Terms and paths are shared.
    A registered function is called by the rules of a native call.
    """
    if isinstance(part, (list, tuple)):
        return type(part)([_own(item) for item in part])
    if not isinstance(part, CompValue):
        return part
    copy = type(part).__new__(type(part))
    for name, value in dict.items(part):  # RDFLib's own access looks up the current row.
        OrderedDict.__setitem__(copy, name, _own(value))
    for name, value in vars(part).items():
        if name == "ctx":
            continue  # The row of an evaluation that is still going on.
        if isinstance(value, MethodType) and value.__self__ is part:
            value = MethodType(as_native(value.__func__), copy)
        vars(copy)[name] = _own(value)
    return copy


def _plain(graph):
    """A graph with the exact class by which RDFLib tells a graph from a dataset."""
    return RDFLibGraph(graph.store, graph.identifier, bind_namespaces="none")


class LocalContext(QueryContext):
    """A context in which a graph that the dataset does not have is empty."""

    def load(self, source, default=False, into=None, **options):
        """Read nothing: RDFLib would open `source`."""

    def pushGraph(self, graph):
        return super().pushGraph(_plain(graph))


def _context(graph, prologue, bindings, dataset=None):
    context = LocalContext(
        graph,
        initBindings={Variable(name): term for name, term in (bindings or {}).items()},
        datasetClause=dataset,
    )
    context.prologue = prologue
    return context


class LocalQueryProcessor(SPARQLProcessor):
    """RDFLib's evaluation of a query, which reads the graph only."""

    def query(self, strOrQuery, initBindings=None, initNs=None, base=None, DEBUG=False):
        query = strOrQuery
        if isinstance(query, str):
            query = translateQuery(parse_query(query), base, initNs)
        algebra = _own(query.algebra)
        _refuse_services(algebra)
        context = _context(self.graph, query.prologue, initBindings, algebra.datasetClause)
        with own_exceptions():
            result = evalPart(context, algebra)
        if "bindings" in result:
            result["bindings"] = _read(result["bindings"])
        return result


def _read(rows):
    with own_exceptions():
        yield from rows


class _Result(Result, SPARQLResult):
    """RDFLib's result, with our formats."""


def evaluate_prepared(graph, query, bindings):
    """RDFLib's result for a prepared query that the native engine cannot translate.

    SELECT without ORDER BY finds its rows while the caller reads them, as in RDFLib.
    """
    return _Result(LocalQueryProcessor(graph).query(query, bindings))


def documents_of(graph, update, prefixes):
    """An update as RDFLib's algebra, and the documents that it loads, read and checked."""
    if isinstance(update, str):
        if prefixes is None:
            prefixes = dict(graph.namespaces())
        update = translateUpdate(parse_update(update), initNs=prefixes)
    for operation in update.algebra:
        _refuse_services(operation)
    return update, LocalUpdateProcessor.loads(graph, update.algebra)


class LocalUpdateProcessor(SPARQLUpdateProcessor):
    """RDFLib's evaluation of an update, in which only LOAD reads other sources."""

    def __init__(self, graph, loads=None):
        super().__init__(graph if isinstance(graph, Dataset) else _plain(graph))
        # Its own reader adds a document in one step, or not at all.
        self._reader = graph
        # The documents of its LOADs, if they have been read already.
        self._loads = loads

    def update(self, strOrQuery, initBindings=None, initNs=None):
        """Run all operations, or none if one fails.

        All documents are read before the first change (ADR 0101).
        """
        update = strOrQuery
        if isinstance(update, str):
            update = translateUpdate(parse_update(update), initNs=initNs)
        operations = _own(update.algebra)
        for operation in operations:
            _refuse_services(operation)
        loads = self._loads
        if loads is None:
            loads = self.loads(self._reader, operations)
        # A single operation changes nothing before it can no longer fail. A native graph
        # is in a transaction already.
        several = len(operations) > 1 and holds_formulas(self._reader)
        with own_exceptions():
            with self._reader._atomic() if several else nullcontext(self._reader) as graph:
                LocalUpdateProcessor(graph)._run(
                    update.prologue, operations, initBindings, iter(loads)
                )

    @staticmethod
    def loads(graph, operations):
        """The documents that these operations load, read and checked."""
        return [
            Load.prepare(
                (index, operation.iri, bool(operation.silent), operation.graphiri), graph, Graph
            )
            for index, operation in enumerate(operations)
            if operation.name == "Load"
        ]

    def _run(self, prologue, operations, bindings, loads):
        for operation in operations:
            if operation.name in ("Modify", "DeleteWhere"):
                self._modify(operation, bindings)
            elif operation.name == "Load":
                next(loads).add_to(self._reader, Graph)
            elif isinstance(self.graph, Dataset):
                self._change_graphs(operation)
            else:
                evalUpdate(self.graph, Update(prologue, [operation]), bindings)

    def _modify(self, operation, bindings):
        """Delete for all solutions, then insert. RDFLib does both for each solution,
        and so deletes statements that it has just inserted.
        """
        if operation.name == "DeleteWhere":
            operation = _delete_what_it_finds(operation)
        # Its dataset raises for a single graph, as in RDFLib.
        own = source = _context(self.graph, operation.prologue, bindings)
        target = self.graph
        if operation.withClause:
            target = own.dataset.get_context(operation.withClause)
            source = own.pushGraph(target)
        elif isinstance(target, Dataset):
            target = target.default_graph
        if operation.using:
            own.dataset
            source = _context(self.graph, operation.prologue, bindings, operation.using)
        # bounded: RDFLib, too, collects all solutions before it changes a graph.
        solutions = list(evalPart(source, operation.where))
        for template, change in ((operation.delete, "remove"), (operation.insert, "add")):
            for solution in solutions if template else ():
                nodes = defaultdict(BNode)
                for triple in _filled(template.triples, solution, nodes):
                    getattr(target, change)(triple)
                for name, triples in template.quads.items():
                    name = solution.get(name)
                    if isinstance(name, IdentifiedNode):
                        graph = own.dataset.get_context(name)
                        for triple in _filled(triples, solution, nodes):
                            getattr(graph, change)(triple)

    def _change_graphs(self, operation):
        context = _context(self.graph, operation.prologue, None)
        context.graph = _plain(self.graph.default_graph)
        # bounded: one entry for each named graph, which Memory keeps anyway.
        graphs = {graph.identifier: graph for graph in self.graph.graphs()}
        if not operation.silent:
            _check_graphs(operation, graphs)
        if operation.name == "Create":
            self.graph.graph(operation.graphiri)
            return
        if operation.name == "Clear" and operation.graphiri == "ALL":
            # RDFLib asks graphs that Memory keeps, which do not know the journal of this store.
            for graph in list(self.graph.store.contexts()):
                self.graph.store.remove((None, None, None), graph)
            return
        change = _ON_GRAPHS[operation.name]
        if operation.graphiri != "NAMED":
            change(context, operation)
            return
        for name, graph in graphs.items():
            # Statements that stay may name a formula.
            if name != context.graph.identifier and not isinstance(graph, QuotedGraph):
                change(context, CompValue(operation.name, graphiri=name))


def _filled(template, solution, nodes):
    """The statements of a template, without those that RDF does not allow or that have
    an unbound variable, as SPARQL prescribes. RDFLib adds the former.
    """
    for triple in template:
        terms = tuple(
            nodes[term] if isinstance(term, BNode) else solution.get(term) for term in triple
        )
        subject, predicate, _ = terms
        if None in terms or isinstance(subject, Literal):
            continue
        if not isinstance(predicate, (BNode, Literal)):
            yield terms


def _check_graphs(operation, graphs):
    """Raise for a graph that has to be there and is not, or the other way round."""
    if operation.name == "Create" and operation.graphiri in graphs:
        raise RuntimeError(f"The graph {operation.graphiri.n3()} already exists")
    needed = operation.graphiri if operation.name in ("Clear", "Drop") else None
    if operation.name == "Move" and operation.graph[0] != operation.graph[1]:
        needed = operation.graph[0]
    if isinstance(needed, URIRef) and needed not in graphs:
        raise RuntimeError(f"The graph {needed.n3()} does not exist")


def _delete_what_it_finds(operation):
    """DELETE WHERE as DELETE with a WHERE: RDFLib's own ignores a variable after GRAPH."""
    where = BGP(operation.triples)
    for name, triples in operation.quads.items():
        where = Join(where, GraphPattern(name, BGP(triples)))
    delete = CompValue("DeleteClause", triples=operation.triples, quads=operation.quads)
    return CompValue("Modify", delete=delete, where=where)
