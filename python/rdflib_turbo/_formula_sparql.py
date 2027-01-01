"""SPARQL as RDFLib evaluates it: on a graph that its Memory holds (ADR 0094), and for
prepared queries that the native engine cannot translate (ADR 0046), and for functions that
need its own expressions or algebra (ADR 0098).

LOAD opens addresses and files, as in RDFLib. FROM and USING do not: they choose
graphs of the dataset, as on a native graph. SERVICE gets its answers as on a native
graph, before the evaluation: RDFLib's own can join them to the wrong rows, and never
asks a SILENT service.
"""

import json
from collections import OrderedDict, defaultdict
from contextlib import nullcontext
from types import MethodType

from pyparsing import ParseResults
from rdflib import BNode, IdentifiedNode, Literal, URIRef, Variable, plugin
from rdflib import Graph as RDFLibGraph
from rdflib.graph import Dataset, QuotedGraph
from rdflib.plugins.sparql.algebra import BGP, Join, translateQuery, translateUpdate, traverse
from rdflib.plugins.sparql.algebra import Graph as GraphPattern
from rdflib.plugins.sparql.evaluate import evalPart
from rdflib.plugins.sparql.parserutils import CompValue
from rdflib.plugins.sparql.processor import SPARQLProcessor, SPARQLResult, SPARQLUpdateProcessor
from rdflib.plugins.sparql.sparql import AlreadyBound, QueryContext, Update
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
from rdflib.query import Result as RDFLibResult

from ._facts import Facts
from ._formulas import holds_formulas
from ._functions import as_native, needs_own_evaluation, own_exceptions
from ._load import Load
from ._operations import _encode, _term
from ._results import Result
from ._service import (
    ATTEMPTS,
    ServiceError,
    Services,
    mentions,
    prepared_text,
    refuse_changed_algebra,
)
from ._sparql_text import parse_query, parse_update
from .graph import Graph
from .store import Store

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
    """RDFLib would open the addresses itself."""
    if asks_a_service(part):
        raise RuntimeError(
            "SPARQL SERVICE is not supported in an algebra that did not come from the text of "
            "its query or update"
        )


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


def _answers(graph, statement, text, bindings, *, update=False):
    """The text for RDFLib's parser, and the endpoint and solutions of each SERVICE in it.

    A native copy of the facts tells which values the endpoints need. In it a formula is
    a blank node, and those never go to an endpoint. Memory has no snapshots, so we ask
    again if the graph changed meanwhile.
    """
    # Also before RDFLib's parser, which never ends for a SERVICE inside a SERVICE.
    if not _asks(text, update):
        return text, []
    if needs_own_evaluation(text) or not holds_formulas(graph):
        _refuse_with_own_evaluation()
    for _ in range(ATTEMPTS):
        statements = _statements(graph)
        services = _services(graph, text, bindings, update)
        if not isinstance(statement, str):
            refuse_changed_algebra(statement, text)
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


def _asks(text, update):
    """Whether a statement has SERVICE, which most statements do not even mention."""
    return mentions(text, "service") and Services.of(Store(), text, ("{}", None, False), update)


def _refuse_with_own_evaluation():
    """RDFLib calls these functions itself, so the native engine cannot tell what to ask."""
    raise NotImplementedError(
        "SERVICE does not work together with a raw=True function or CUSTOM_EVALS of RDFLib. "
        "Register the function without raw=True"
    )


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
            # the translation: it still has each SERVICE, so it goes.
            part.graph = traverse(part.graph, visitPre=replace)
            del part["graph"]
            return part
        if part.name != "ServiceGraphPattern":
            return None
        address, rows = answers[part.place]
        if part.term != address:
            raise RuntimeError(f"SERVICE {part.term} got the answers of {address}")
        used.add(part.place)
        return CompValue("ToMultiSet", p=CompValue("values", res=_Rows(rows)), _vars=part._vars)

    algebra = traverse(algebra, visitPre=replace)
    return algebra, used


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


class _Question:
    """What `_Rows` gives before its rows, to learn the values that they must fit."""

    def items(self):
        yield self, self


class _Rows:
    """The solutions of a SERVICE, without those that cannot fit the row that reads them.

    RDFLib reads them again for each row of the rest of the query, and compares them all.
    Solutions without a value for some variables are kept apart by what they bind.
    """

    def __init__(self, rows):
        self._rows = rows
        self._places = {}
        for place, row in enumerate(rows):
            self._places.setdefault(tuple(sorted(row)), []).append(place)
        # bounded: one index for each set of variables that the rest of the query binds.
        self._indexes = {}

    def __iter__(self):
        question = _Question()
        yield question
        for place in self.candidates(question.bindings):
            yield self._rows[place]

    def candidates(self, bindings):
        """The places of the rows that can fit, in their order."""
        found = []
        for bound, places in self._places.items():
            shared = tuple(name for name in bound if name in bindings)
            index = self._indexes.get((bound, shared))
            if index is None:
                index = self._indexes[bound, shared] = {}
                for place in places:
                    row = self._rows[place]
                    index.setdefault(tuple(row[name] for name in shared), []).append(place)
            found += index.get(tuple(bindings[name] for name in shared), ())
        return sorted(found)


class _AnsweringContext(QueryContext):
    """A context that tells `_Rows` its values."""

    def clone(self, bindings=None):
        copy = super().clone(bindings)
        copy.__class__ = _AnsweringContext
        return copy

    def __setitem__(self, name, value):
        if type(name) is _Question:
            name.bindings = self.bindings
            raise AlreadyBound  # So RDFLib takes the next row.
        super().__setitem__(name, value)


class LocalContext(_AnsweringContext):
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
        text, answers = _answers(self.graph, query, text, initBindings)
        if answers:
            query = translateQuery(_number_services(parse_query(text)))
            query.algebra, used = _with_answers(query.algebra, answers)
            _check_all_used(answers, used)
        elif isinstance(query, str):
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


# RDFLib's `query` takes the name of a result class.
RESULT = "rdflib-turbo:SPARQLResult"
plugin.register(RESULT, RDFLibResult, __name__, _Result.__name__)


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
        text = _text(update, prefixes)
        if _asks(text, True):
            _refuse_with_own_evaluation()
        update = translateUpdate(parse_update(update), initNs=prefixes)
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
        text = _text(update, initNs)
        text, answers = _answers(self._reader, update, text, initBindings, update=True)
        if answers:
            update = translateUpdate(_number_services(parse_update(text)))
            used = set()
            for operation in update.algebra:
                if operation.name == "Modify":
                    operation["where"], found = _with_answers(operation.where, answers)
                    used |= found
            _check_all_used(answers, used)
        elif isinstance(update, str):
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
