"""SPARQL on a graph that RDFLib's Memory holds, as RDFLib evaluates it (ADR 0094).

LOAD opens addresses and files, as in RDFLib. FROM and USING do not: they choose
graphs of the dataset, as on a native graph. SERVICE gets its answers as on a native
graph, before the evaluation: RDFLib's own can join them to the wrong rows, and never
asks a SILENT service.
"""

import json
from collections import defaultdict
from contextlib import nullcontext

from pyparsing import ParseResults
from rdflib import BNode, IdentifiedNode, Literal, URIRef, Variable
from rdflib import Graph as RDFLibGraph
from rdflib.graph import Dataset, QuotedGraph
from rdflib.plugins.sparql.algebra import BGP, Join, translateQuery, translateUpdate, traverse
from rdflib.plugins.sparql.algebra import Graph as GraphPattern
from rdflib.plugins.sparql.evaluate import evalPart
from rdflib.plugins.sparql.parser import parseQuery, parseUpdate
from rdflib.plugins.sparql.parserutils import CompValue
from rdflib.plugins.sparql.processor import SPARQLProcessor, SPARQLUpdateProcessor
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

from ._facts import Facts
from ._load import Load
from ._operations import _encode, _term
from ._service import ATTEMPTS, ServiceError, Services, prepared_text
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


def _text(statement, prefixes, base=None):
    """The text of a query or update, also of a prepared one, with its prefixes."""
    if not isinstance(statement, str):
        return prepared_text(statement) or ""
    lines = [f"BASE <{base}>"] if base else []
    lines += [f"PREFIX {prefix}: <{namespace}>" for prefix, namespace in (prefixes or {}).items()]
    return "\n".join([*lines, statement])


def _statements(graph):
    # bounded: as many as the graph, which Memory holds anyway.
    return set(graph.quads() if isinstance(graph, Dataset) else graph)


def _answers(graph, text, bindings, *, update=False):
    """The text for RDFLib's parser, and the endpoint and solutions of each SERVICE in it.

    A native copy of the facts tells which values the endpoints need. In it a formula is
    a blank node, and those never go to an endpoint. Memory has no snapshots, so we ask
    again if the graph changed meanwhile.
    """
    # Most statements end here.
    if "service" not in text.lower():
        return text, []
    for _ in range(ATTEMPTS):
        statements = _statements(graph)
        services = _services(graph, text, bindings, update)
        if services is None:
            return text, []
        services.ask()
        if _statements(graph) == statements:
            tables = [
                (URIRef(address), start, pattern, json.loads(solutions))
                for address, start, pattern, solutions in services.native.tables()
            ]
            return _without_patterns(text, tables), [
                (address, _solutions(table)) for address, _, _, table in tables
            ]
    raise ServiceError("The graph changed each time while SERVICE got its answers")


def _services(graph, text, bindings, update):
    facts = Facts(graph)
    store = facts.graph.store
    given = {
        str(Variable(name)): _encode(facts.name_of(term)) for name, term in (bindings or {}).items()
    }
    if isinstance(graph, Dataset):
        scope = None if update or graph.default_union else "", graph.default_union
    else:
        scope = store._graph(facts.graph), False
    return Services.of(store.backend, text, (json.dumps(given), *scope), update)


def _without_patterns(text, tables):
    """The text with only the variables of each pattern that an endpoint has answered.

    RDFLib's parser never ends for a SERVICE inside a SERVICE.
    """
    # The places do not count escapes.
    if "\\u" in text.lower():
        return text
    source = text.encode()
    for _, start, pattern, table in reversed(tables):
        names = " ".join(f"?{name}" for name in table["variables"])
        short = f"{{ SELECT {names} {{ }} }}" if names else "{ }"
        source = source[:start] + short.encode() + source[start + len(pattern.encode()) :]
    return source.decode()


def _solutions(table):
    return [{Variable(name): _term(term) for name, term in row.items()} for row in table["rows"]]


def _service_parts(part):
    """The SERVICE parts of a parsed statement, in the order of the text."""
    if isinstance(part, CompValue):
        if part.name == "ServiceGraphPattern":
            yield part
            return
        part = part.values()
    elif not isinstance(part, (list, tuple, ParseResults)):
        return
    for inner in part:
        yield from _service_parts(inner)


def _number_services(parsed):
    for place, part in enumerate(_service_parts(parsed)):
        part["place"] = place
    return parsed


def _check_all_used(answers, used):
    if len(used) != len(answers):
        raise RuntimeError("A SERVICE of this statement could not get its answers")


def _with_answers(algebra, answers):
    """The algebra with the solutions of each SERVICE in its place."""
    used = set()

    def replace(part):
        if not isinstance(part, CompValue):
            return None
        if part.name in ("Builtin_EXISTS", "Builtin_NOTEXISTS"):
            # RDFLib evaluates this attribute. The entry with its name is the pattern before
            # the translation.
            part.graph = traverse(part.graph, visitPre=replace)
            return part
        if part.name != "ServiceGraphPattern":
            return None
        address, rows = answers[part.place]
        if part.term != address:
            raise RuntimeError(f"SERVICE {part.term} got the answers of {address}")
        used.add(part.place)
        return CompValue("ToMultiSet", p=CompValue("values", res=rows), _vars=part._vars)

    algebra = traverse(algebra, visitPre=replace)
    return algebra, used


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
        text = _text(query, initNs, base)
        text, answers = _answers(self.graph, text, initBindings)
        if answers:
            query = translateQuery(_number_services(parseQuery(text)))
            query.algebra, used = _with_answers(query.algebra, answers)
            _check_all_used(answers, used)
        elif isinstance(query, str):
            query = translateQuery(parseQuery(query), base, initNs)
        context = _context(self.graph, query.prologue, initBindings, query.algebra.datasetClause)
        return evalPart(context, query.algebra)


class LocalUpdateProcessor(SPARQLUpdateProcessor):
    """RDFLib's evaluation of an update, in which only LOAD reads other sources."""

    def __init__(self, graph):
        super().__init__(graph if isinstance(graph, Dataset) else _plain(graph))
        # Its own reader adds a document in one step, or not at all.
        self._reader = graph

    def update(self, strOrQuery, initBindings=None, initNs=None, *, loads=None):
        """Run all operations, or none if one fails.

        All documents are read before the first change (ADR 0095). ``loads`` has them if
        that is done already.
        """
        update = strOrQuery
        text = _text(update, initNs)
        text, answers = _answers(self._reader, text, initBindings, update=True)
        if answers:
            update = translateUpdate(_number_services(parseUpdate(text)))
            used = set()
            for operation in update.algebra:
                if operation.name == "Modify":
                    operation["where"], found = _with_answers(operation.where, answers)
                    used |= found
            _check_all_used(answers, used)
        elif isinstance(update, str):
            update = translateUpdate(parseUpdate(update), initNs=initNs)
        if loads is None:
            loads = [
                Load.prepare(
                    (index, operation.iri, bool(operation.silent), operation.graphiri),
                    self._reader,
                    Graph,
                )
                for index, operation in enumerate(update.algebra)
                if operation.name == "Load"
            ]
        # A single operation changes nothing before it can no longer fail.
        several = len(update.algebra) > 1
        with self._reader._atomic() if several else nullcontext(self._reader) as graph:
            LocalUpdateProcessor(graph)._run(update, initBindings, iter(loads))

    def _run(self, update, bindings, loads):
        for operation in update.algebra:
            if operation.name in ("Modify", "DeleteWhere"):
                self._modify(operation, bindings)
            elif operation.name == "Load":
                next(loads).add_to(self._reader, Graph)
            elif isinstance(self.graph, Dataset):
                self._change_graphs(operation)
            else:
                evalUpdate(self.graph, Update(update.prologue, [operation]), bindings)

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
