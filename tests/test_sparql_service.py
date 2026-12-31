"""``SERVICE`` in SPARQL, against a local endpoint that evaluates what it gets (ADR 0096)."""

import json
import logging
import re
import threading
import urllib.request
from contextlib import contextmanager, nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from urllib.error import HTTPError
from urllib.parse import parse_qs

import pytest
from rdflib import XSD, BNode, Literal, URIRef, Variable
from rdflib.graph import Graph as ReferenceGraph
from rdflib.graph import QuotedGraph
from rdflib.plugins.sparql import evaluate, prepareQuery
from rdflib.plugins.sparql.algebra import translateQuery
from rdflib.plugins.sparql.parser import parseQuery
from rdflib.plugins.stores.memory import Memory
from rdflib_turbo import Dataset, DirectionalLiteral, Graph, Result, Store
from rdflib_turbo._formula_sparql import _check_all_used, _number_services, _with_answers
from rdflib_turbo._formulas import holds_formulas, move_to_memory
from rdflib_turbo._service import ServiceError, Services

P, Q, R = URIRef("urn:p"), URIRef("urn:q"), URIRef("urn:r")
HERE = """
<urn:a> <urn:q> 1 . <urn:b> <urn:q> 2 . <urn:c> <urn:q> 3 . <urn:d> <urn:q> 4 .
<urn:a> <urn:name> "a", "a"@en . <urn:b> <urn:name> "b"@EN . _:n <urn:name> "n" .
<urn:a> <urn:of> _:n .
"""
THERE = """
<urn:a> <urn:p> 10, 11 . <urn:b> <urn:p> 20 . <urn:e> <urn:p> 50 . <urn:b> <urn:r> "x" .
<urn:x> <urn:label> "a", "a"@en, "b"@en, "n" . <urn:a> <urn:q> 1 . <urn:b> <urn:q> 9 .
"""


class Endpoint:
    """A SPARQL endpoint with its own graph. `mode` says what it does wrong."""

    def __init__(self, address, graph):
        self.address, self.graph, self.mode, self.requests = address, graph, "", []
        self.given, self.type = None, "application/sparql-results+json"

    def answer(self, method, query):
        self.requests.append((method, query))
        if self.given is not None:
            return 200, self.given.encode()
        if self.mode == "fails" or (self.mode == "refuses VALUES" and "VALUES" in query):
            return 500, b"no"
        if self.mode == "status":
            return 204, b""
        if self.mode in ("garbage", "boolean"):
            return 200, {"garbage": b"<html>", "boolean": b'{"head": {}, "boolean": true}'}[
                self.mode
            ]
        if self.mode == "ignores VALUES":
            query = query[: query.rindex("\nVALUES")] if "\nVALUES" in query else query
        found = json.loads(self.graph.query(query).serialize(format="json"))
        if self.mode == "leaves values out":
            for row in found["results"]["bindings"]:
                row.pop("s", None)
        return 200, json.dumps(found).encode()


@contextmanager
def served(turtle):
    class Handler(BaseHTTPRequestHandler):
        def send(self, method, form):
            status, body = endpoint.answer(method, parse_qs(form)["query"][0])
            self.send_response(status)
            if endpoint.type is not None:
                self.send_header("Content-Type", endpoint.type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.send("GET", self.path.partition("?")[2])

        def do_POST(self):
            self.send("POST", self.rfile.read(int(self.headers["Content-Length"])).decode())

        def log_message(self, *arguments):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        graph = Graph().parse(data=turtle, format="turtle")
        endpoint = Endpoint(f"http://127.0.0.1:{server.server_port}/sparql", graph)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        yield endpoint
        server.shutdown()
        thread.join()


@pytest.fixture(autouse=True)
def only_our_requests(monkeypatch):
    """RDFLib's evaluation of formulas must find each `SERVICE` answered."""
    original = evaluate.evalServiceQuery

    def ask(context, part):
        # RDFLib's own graphs, which some tests compare with, do ask.
        if isinstance(context.graph.store, Memory):
            return original(context, part)
        pytest.fail(f"RDFLib asked {part.term} itself")

    monkeypatch.setattr(evaluate, "evalServiceQuery", ask)


@pytest.fixture
def endpoint():
    with served(THERE) as endpoint:
        yield endpoint


@pytest.fixture(params=["native", "formulas"])
def stored(request):
    """Gives a graph as it is, or in the Memory of RDFLib, where N3 formulas would move it."""

    def stored(graph):
        if request.param == "formulas":
            move_to_memory(graph.store)
        return graph

    return stored


@pytest.fixture
def local(stored):
    return lambda: stored(Graph().parse(data=HERE, format="turtle"))


def solutions(result):
    # The names of blank nodes are new in each graph.
    return sorted(
        sorted(
            (str(name), "_" if isinstance(term, BNode) else term.n3()) for name, term in row.items()
        )
        for row in result.bindings
    )


def with_all_data_here(query, there=THERE, here=HERE):
    """The standard's answer: `SERVICE` as a graph of the same dataset."""
    dataset = Dataset()
    dataset.parse(data=here, format="turtle")
    dataset.graph(URIRef("urn:there")).parse(data=there, format="turtle")
    return solutions(
        dataset.query(re.sub(r"SERVICE( SILENT)? <\{url\}>", "GRAPH <urn:there>", query))
    )


PATTERNS = [
    "SERVICE <{url}> { ?s <urn:p> ?o }",
    "?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o }",
    "SERVICE <{url}> { ?s <urn:p> ?o } ?s <urn:q> ?n",
    "?s <urn:q> ?n OPTIONAL { SERVICE <{url}> { ?s <urn:p> ?o } }",
    "?s <urn:q> ?n OPTIONAL { SERVICE <{url}> { ?s <urn:p> ?o } FILTER(?n < 2) }",
    "?s <urn:q> ?n MINUS { SERVICE <{url}> { ?s <urn:p> ?o } }",
    "?s <urn:q> ?n FILTER EXISTS { SERVICE <{url}> { ?s <urn:p> ?o } }",
    "?s <urn:q> ?n FILTER NOT EXISTS { SERVICE <{url}> { ?s <urn:p> ?o FILTER(?o > 15) } }",
    "{ ?s <urn:q> ?n } UNION { SERVICE <{url}> { ?s <urn:p> ?o } }",
    "SERVICE <{url}> { ?s <urn:p> ?o OPTIONAL { ?s <urn:r> ?r } } OPTIONAL { ?s <urn:q> ?n }",
    # Values that only some solutions have, on either side.
    "?s <urn:q> ?n OPTIONAL { ?s <urn:name> ?m } SERVICE <{url}> { ?x <urn:label> ?m }",
    "?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o OPTIONAL { ?s <urn:q> ?n } }",
    # The same variable twice: an endpoint may hold another value.
    "?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:q> ?n }",
    "?s <urn:name> ?m . SERVICE <{url}> { ?x <urn:label> ?m }",
    # Batching must not change what the endpoint counts, cuts off or skips.
    "?s <urn:q> ?n . SERVICE <{url}> { SELECT ?s (COUNT(*) AS ?c) { ?s <urn:p> ?o } GROUP BY ?s }",
    "?s <urn:q> ?n . SERVICE <{url}> { SELECT ?s ?o { ?s <urn:p> ?o } ORDER BY ?o LIMIT 2 }",
    "?s <urn:q> ?n . SERVICE <{url}> { SELECT ?s ?o { ?s <urn:p> ?o } ORDER BY DESC(?o) OFFSET 1 }",
    "?s <urn:q> ?n . SERVICE <{url}> { SELECT DISTINCT ?s { ?s <urn:p> ?o } }",
    "?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o BIND(?o + 1 AS ?more) }",
    # Two services, of which the second depends on the first.
    "?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o } SERVICE <{url}> { ?s <urn:r> ?r }",
    "SERVICE <{url}> { ?s <urn:p> ?o } OPTIONAL { SERVICE <{url}> { ?s <urn:r> ?r } }",
    "{ SELECT ?s { ?s <urn:q> ?n FILTER(?n < 3) } } SERVICE <{url}> { ?s <urn:p> ?o }",
    "VALUES ?s { <urn:a> <urn:e> } SERVICE <{url}> { ?s <urn:p> ?o }",
    "BIND(<urn:b> AS ?s) SERVICE <{url}> { ?s <urn:p> ?o }",
    "SERVICE <{url}> { }",
    "SERVICE <{url}> { ?s <urn:none> ?o }",
]


@pytest.mark.parametrize("mode", ["", "ignores VALUES"])
@pytest.mark.parametrize("pattern", PATTERNS)
def test_the_solutions_are_those_of_the_standard(endpoint, pattern, mode, local):
    endpoint.mode = mode
    query = f"SELECT * {{ {pattern} }}"
    found = local().query(query.replace("{url}", endpoint.address))
    assert solutions(found) == with_all_data_here(query)


def test_nothing_of_a_row_reaches_into_the_pattern(endpoint, local):
    """SPARQL evaluates the pattern by itself. RDFLib would count for each row, and see ?n."""
    graph, rows = local(), "?s <urn:q> ?n ."
    service = f"SERVICE <{endpoint.address}>"
    found = graph.query(
        f"SELECT * {{ {rows} {service} {{ SELECT (COUNT(*) AS ?c) {{ ?s <urn:p> ?o }} }} }}"
    )
    assert [row.c for row in found] == [Literal(4)] * 4
    found = graph.query(f"SELECT * {{ {rows} {service} {{ ?s <urn:p> ?o FILTER(!BOUND(?n)) }} }}")
    assert sorted(row.o.toPython() for row in found) == [10, 11, 20]


MANY = 250
WIDE = "".join(f"<urn:s{i}> <urn:q> {i} .\n" for i in range(MANY))
FAR = "".join(f"<urn:s{i}> <urn:p> {i % 7}, {i % 5} .\n" for i in range(0, MANY + 20, 2))


@pytest.mark.parametrize("mode", ["", "ignores VALUES"])
@pytest.mark.parametrize(
    ("pattern", "requests"),
    [
        ("?s <urn:p> ?o", 3),
        ("SELECT ?s (SUM(?o) AS ?t) { ?s <urn:p> ?o } GROUP BY ?s", 3),
        # Each request would cut off something else.
        ("SELECT ?s ?o { ?s <urn:p> ?o } ORDER BY ?o ?s LIMIT 30", 1),
        ("SELECT ?s ?o { ?s <urn:p> ?o } ORDER BY ?o ?s OFFSET 200", 1),
    ],
)
def test_many_rows_go_in_batches_unless_that_could_change_the_answer(
    pattern, requests, mode, stored
):
    query = f"SELECT * {{ ?s <urn:q> ?n . SERVICE <{{url}}> {{ {pattern} }} }}"
    with served(FAR) as endpoint:
        endpoint.mode = mode
        graph = stored(Graph().parse(data=WIDE, format="turtle"))
        found = graph.query(query.replace("{url}", endpoint.address))
        assert solutions(found) == with_all_data_here(query, FAR, WIDE)
        assert len(endpoint.requests) == requests
        assert all(("VALUES" in query) == (requests > 1) for _, query in endpoint.requests)


def test_blank_nodes_of_different_answers_are_different_nodes(stored):
    there = "".join(f"<urn:s{i}> <urn:p> [ <urn:v> {i} ] .\n" for i in range(MANY))
    with served(there) as endpoint:
        graph = stored(Graph().parse(data=WIDE, format="turtle"))
        found = graph.query(
            f"SELECT ?o {{ ?s <urn:q> ?n . SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
        )
        nodes = [row.o for row in found]
    assert len(endpoint.requests) == 3
    assert len(set(nodes)) == len(nodes) == MANY
    assert all(isinstance(node, BNode) for node in nodes)


def test_short_queries_are_sent_as_get_and_long_ones_as_post(endpoint, local):
    graph = local()
    graph.query(f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}")
    graph.query(
        f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o FILTER(?o != '{'x' * 600}') }} }}"
    )
    assert [method for method, _ in endpoint.requests] == ["GET", "POST"]


def test_nothing_is_asked_without_a_row_to_join(endpoint, local):
    found = local().query(
        f"SELECT * {{ ?s <urn:none> ?n . SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    )
    assert not list(found)
    assert not endpoint.requests


def test_the_words_of_the_query_reach_the_endpoint_with_their_prefixes(endpoint, local):
    base, name = endpoint.address.rsplit("/", 1)
    found = local().query(
        f"PREFIX far: <{base}/> PREFIX u: <urn:> PREFIX unused: <urn:unused:> "
        f"SELECT * {{ SERVICE far:{name} {{ u:a u:p ?o }} }}"
    )
    assert {row.o for row in found} == {Literal(10), Literal(11)}
    ((_, query),) = endpoint.requests
    assert "unused" not in query


def test_a_relative_endpoint_uses_the_base(endpoint, local):
    base, name = endpoint.address.rsplit("/", 1)
    found = local().query(
        f"BASE <{base}/> SELECT * {{ SERVICE <{name}> {{ <urn:a> <urn:p> ?o }} }}"
    )
    assert len(found) == 2


@pytest.mark.parametrize("silent", ["", "SILENT "])
def test_a_variable_as_endpoint_is_an_error(endpoint, silent, local):
    with pytest.raises(NotImplementedError, match="SERVICE with the variable"):
        local().query(
            f"SELECT * {{ VALUES ?e {{ <{endpoint.address}> }} SERVICE {silent}?e {{ ?s ?p ?o }} }}"
        )
    assert not endpoint.requests


@pytest.mark.parametrize("address", ["file:///etc/hosts", "urn:x", "ftp://127.0.0.1/x"])
def test_an_endpoint_is_a_web_address(address, local):
    with pytest.raises(ServiceError, match="no http or https address"):
        local().query(f"SELECT * {{ SERVICE <{address}> {{ ?s ?p ?o }} }}")


WRONG = [
    ("fails", HTTPError, "500"),
    ("refuses VALUES", HTTPError, "500"),
    ("status", ServiceError, "status 204"),
    ("garbage", ServiceError, "in JSON only"),
    ("boolean", ServiceError, "no solutions"),
    ("leaves values out", ServiceError, "without a value for"),
]


@pytest.mark.parametrize(("mode", "error", "text"), WRONG)
def test_a_failure_is_an_error_and_silent_keeps_the_rows(
    endpoint, caplog, mode, error, text, local
):
    endpoint.mode = mode
    query = f"SELECT * {{ ?s <urn:q> ?n . SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    graph = local()
    with pytest.raises(error, match=text):
        graph.query(query)
    assert not caplog.records
    with caplog.at_level(logging.WARNING, "rdflib_turbo"):
        found = graph.query(query.replace("SERVICE", "SERVICE SILENT"))
    assert solutions(found) == solutions(graph.query("SELECT * { ?s <urn:q> ?n }"))
    (record,) = caplog.records
    assert endpoint.address in record.getMessage()


# Values that are easily lost: RDFLib drops the direction, and the others count as false.
EASILY_LOST = {
    "urn:direction": DirectionalLiteral("\u0633\u0644\u0627\u0645", "ar", "rtl"),
    "urn:zero": Literal(0),
    "urn:zero-double": Literal("0.0E0", datatype=XSD.double, normalize=False),
    "urn:false": Literal(False),
    "urn:empty": Literal(""),
    "urn:empty-language": Literal("", lang="en"),
    "urn:spaces": Literal(" x "),
}
# Written by hand, so that no writer of ours decides what an endpoint may send.
AS_JSON = """{"head": {"vars": ["s", "o"]}, "results": {"bindings": [
{"s": {"type": "uri", "value": "urn:direction"}, "o": {"type": "literal",
  "value": "\u0633\u0644\u0627\u0645", "xml:lang": "ar", "its:dir": "rtl"}},
{"s": {"type": "uri", "value": "urn:zero"}, "o": {"type": "literal", "value": "0",
  "datatype": "http://www.w3.org/2001/XMLSchema#integer"}},
{"s": {"type": "uri", "value": "urn:zero-double"}, "o": {"type": "literal", "value": "0.0E0",
  "datatype": "http://www.w3.org/2001/XMLSchema#double"}},
{"s": {"type": "uri", "value": "urn:false"}, "o": {"type": "literal", "value": "false",
  "datatype": "http://www.w3.org/2001/XMLSchema#boolean"}},
{"s": {"type": "uri", "value": "urn:empty"}, "o": {"type": "literal", "value": ""}},
{"s": {"type": "uri", "value": "urn:empty-language"}, "o": {"type": "literal", "value": "",
  "xml:lang": "en"}},
{"s": {"type": "uri", "value": "urn:spaces"}, "o": {"type": "literal", "value": " x "}}
]}}"""
AS_XML = """<?xml version="1.0"?>
<sparql xmlns="http://www.w3.org/2005/sparql-results#" xmlns:its="http://www.w3.org/2005/11/its">
<head><variable name="s"/><variable name="o"/></head><results>
<result><binding name="s"><uri>urn:direction</uri></binding><binding name="o"><literal
  xml:lang="ar" its:version="2.0" its:dir="rtl">\u0633\u0644\u0627\u0645</literal></binding></result>
<result><binding name="s"><uri>urn:zero</uri></binding><binding name="o"><literal
  datatype="http://www.w3.org/2001/XMLSchema#integer">0</literal></binding></result>
<result><binding name="s"><uri>urn:false</uri></binding><binding name="o"><literal
  datatype="http://www.w3.org/2001/XMLSchema#boolean">false</literal></binding></result>
<result><binding name="s"><uri>urn:empty</uri></binding><binding name="o"><literal/></binding>
</result></results></sparql>"""


def exact(pairs):
    return {str(s): (type(o), o.n3()) for s, o in pairs}


@pytest.mark.parametrize("kind", ["native", "transaction", "formulas"])
def test_directions_and_values_that_count_as_false_arrive_unchanged(endpoint, kind):
    endpoint.given = AS_JSON
    graph = Graph()
    if kind == "formulas":
        move_to_memory(graph.store)
    expected = exact(EASILY_LOST.items())
    service = f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }}"
    with graph.transaction() if kind == "transaction" else nullcontext(graph) as target:
        found = target.query(f"SELECT ?s ?o {{ {service} }}")
        assert exact(found) == expected
        target.update(f"INSERT {{ ?s <urn:got> ?o }} WHERE {{ {service} }}")
    assert exact(graph.subject_objects(URIRef("urn:got"))) == expected


def test_json_with_another_content_type_is_read(endpoint, local):
    """As in RDFLib, only the content counts."""
    endpoint.given, endpoint.type = AS_JSON, "text/plain"
    found = local().query(f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}")
    assert len(found) == len(EASILY_LOST)


@pytest.mark.parametrize("format", ["json", "xml"])
def test_an_answer_can_be_written_and_read_again(endpoint, format, local):
    endpoint.given = AS_JSON
    found = local().query(f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}")
    again = Result.parse(BytesIO(found.serialize(format=format)), format=format)
    # Both readers normalize numbers, as in RDFLib.
    double = Literal("0.0E0", datatype=XSD.double)
    expected = exact({**EASILY_LOST, "urn:zero-double": double}.items())
    assert exact((row.s, row.o) for row in again) == expected


@pytest.mark.parametrize("content_type", ["application/sparql-results+xml", None])
def test_an_answer_in_xml_is_an_error_as_in_rdflib(endpoint, caplog, content_type, local):
    """We ask for JSON only. An answer in XML gives an error, and never half of the values."""
    endpoint.given, endpoint.type = AS_XML, content_type
    text = re.escape(
        f"SERVICE <{endpoint.address}> gave an answer that cannot be used "
        f"(Content-Type: {content_type or 'none'}): SERVICE reads SPARQL results in JSON only"
    )
    service = f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }}"
    with pytest.raises(ValueError):
        list(ReferenceGraph().query(f"SELECT * {{ {service} }}"))
    graph = local()
    before = set(graph)
    with pytest.raises(ServiceError, match=text):
        graph.query(f"SELECT * {{ {service} }}")
    with pytest.raises(ServiceError, match=text):
        graph.update(f"INSERT {{ ?s <urn:got> ?o }} WHERE {{ {service} }}")
    assert set(graph) == before
    with caplog.at_level(logging.WARNING, "rdflib_turbo"):
        found = graph.query(f"SELECT * {{ {service.replace('SERVICE', 'SERVICE SILENT')} }}")
    assert found.bindings == [{}]
    assert len(caplog.records) == 1


def test_silent_uses_an_endpoint_that_works(endpoint, local):
    query = "SELECT * { ?s <urn:q> ?n . SERVICE SILENT <{url}> { ?s <urn:p> ?o } }"
    found = local().query(query.replace("{url}", endpoint.address))
    assert solutions(found) == with_all_data_here(query)


def test_every_kind_of_query(endpoint, local):
    graph, service = local(), f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }}"
    assert graph.query(f"ASK {{ {service} }}").askAnswer
    assert not graph.query(f"ASK {{ {service} FILTER(?o > 99) }}").askAnswer
    made = graph.query(f"CONSTRUCT {{ ?s <urn:made> ?o }} {{ ?s <urn:q> ?n . {service} }}").graph
    assert len(made) == 3
    assert len(graph.query(f"DESCRIBE ?s {{ {service} }}").graph) > 0


def test_prepared_queries_and_initial_bindings(endpoint, local):
    query = "SELECT * { ?s u:q ?n . SERVICE <%s> { ?s u:p ?o } }" % endpoint.address
    prepared = prepareQuery(query, initNs={"u": "urn:"})
    graph = local()
    assert solutions(graph.query(prepared)) == solutions(graph.query(query, initNs={"u": "urn:"}))
    found = graph.query(prepared, initBindings={"s": URIRef("urn:a")})
    assert {row.o for row in found} == {Literal(10), Literal(11)}
    assert "<urn:a>" in endpoint.requests[-1][1]
    assert "<urn:b>" not in endpoint.requests[-1][1]


def test_datasets_and_their_graphs(endpoint, stored):
    query = f"SELECT * {{ ?s <urn:q> ?n . SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    dataset = Dataset()
    dataset.graph(URIRef("urn:g")).add((URIRef("urn:a"), Q, Literal(1)))
    stored(dataset)
    assert len(dataset.query(query)) == 0
    assert len(dataset.graph(URIRef("urn:g")).query(query)) == 2
    in_graph = query.replace("?s <urn:q> ?n .", "GRAPH ?g { ?s <urn:q> ?n }")
    assert len(dataset.query(in_graph)) == 2
    dataset.default_union = True
    assert len(dataset.query(query)) == 2


def test_a_query_in_a_transaction_sees_its_changes(endpoint):
    graph = Graph()
    query = f"SELECT * {{ ?s <urn:q> ?n . SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    with graph.transaction() as pending:
        pending.add((URIRef("urn:b"), Q, Literal(1)))
        assert len(pending.query(query)) == 1
    assert len(graph.query(query)) == 1


def test_the_answers_belong_to_the_graph_that_was_asked_about(endpoint, local):
    """Another writer changes the graph while the endpoint answers."""
    graph = local()
    answer = endpoint.answer

    def slowly(method, query):
        graph.remove((None, Q, None))
        return answer(method, query)

    endpoint.answer = slowly
    query = "SELECT * { ?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o } }"
    formulas = holds_formulas(graph)
    found = graph.query(query.replace("{url}", endpoint.address))
    # Memory has no snapshots: the query then starts again.
    assert solutions(found) == ([] if formulas else with_all_data_here(query))


def without_blank_nodes(graph):
    return {row for row in graph if not any(isinstance(term, BNode) for term in row)}


UPDATES = [
    "INSERT { ?s <urn:new> ?o } WHERE { ?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o } }",
    "DELETE { ?s <urn:q> ?n } WHERE { ?s <urn:q> ?n . SERVICE <{url}> { ?s <urn:p> ?o } }",
    "INSERT DATA { <urn:z> <urn:z> 1 } ; "
    "INSERT { ?s <urn:new> ?o } WHERE { SERVICE <{url}> { ?s <urn:p> ?o } } ; "
    "DELETE { ?s <urn:new> 10 } WHERE { ?s <urn:new> 10 }",
]


@pytest.mark.parametrize("update", UPDATES)
@pytest.mark.parametrize("staged", [False, True])
def test_updates(endpoint, update, staged, local):
    graph = local()
    text = update.replace("{url}", endpoint.address)
    if staged and holds_formulas(graph):
        pytest.skip("RDFLib's Memory has no transactions")
    if staged:
        with graph.transaction() as pending:
            pending.update(text)
    else:
        graph.update(text)
    expected = Dataset()
    expected.parse(data=HERE, format="turtle")
    expected.graph(URIRef("urn:there")).parse(data=THERE, format="turtle")
    expected.update(update.replace("SERVICE <{url}>", "GRAPH <urn:there>"))
    assert len(graph) == len(expected.default_graph)
    assert without_blank_nodes(graph) == without_blank_nodes(expected.default_graph)


def test_an_update_searches_the_graphs_of_its_dataset(endpoint, stored):
    update = UPDATES[0].replace("{url}", endpoint.address)
    for union, count in (False, 0), (True, 2):
        dataset = Dataset(default_union=union)
        dataset.graph(URIRef("urn:g")).add((URIRef("urn:a"), Q, Literal(1)))
        stored(dataset)
        dataset.update(update)
        assert len(dataset.default_graph) == count
    graph = dataset.graph(URIRef("urn:g"))
    graph.update(update)
    assert len(graph) == 3


def test_a_service_after_a_change_that_it_may_depend_on_is_an_error(endpoint, local):
    graph = local()
    before = set(graph)
    with pytest.raises(NotImplementedError):
        graph.update(
            "INSERT DATA { <urn:e> <urn:q> 5 } ; " + UPDATES[0].replace("{url}", endpoint.address)
        )
    assert set(graph) == before
    assert not endpoint.requests


def test_a_failed_service_changes_nothing(endpoint, local):
    endpoint.mode = "fails"
    graph = local()
    before = set(graph)
    with pytest.raises(HTTPError):
        graph.update(UPDATES[2].replace("{url}", endpoint.address))
    assert set(graph) == before


@pytest.mark.parametrize("always", [False, True])
def test_an_update_asks_again_if_the_graph_changed_meanwhile(endpoint, always, local):
    graph = local()
    answer, added = endpoint.answer, []

    def slowly(method, query):
        if always or not added:
            added.append(URIRef(f"urn:new{len(added)}"))
            endpoint.graph.add((added[-1], P, Literal(1)))
            graph.add((added[-1], Q, Literal(1)))
        return answer(method, query)

    endpoint.answer = slowly
    text = UPDATES[0].replace("{url}", endpoint.address)
    if always:
        with pytest.raises(ServiceError, match="changed each time"):
            graph.update(text)
        assert not list(graph.triples((None, URIRef("urn:new"), None)))
    else:
        graph.update(text)
        assert (added[0], URIRef("urn:new"), Literal(1)) in graph
        assert len(endpoint.requests) == 2


def test_load_and_service_in_one_update(endpoint, tmp_path, local):
    document = tmp_path / "a.ttl"
    document.write_text("<urn:l> <urn:l> 1 .")
    graph = local()
    graph.update(
        f"LOAD <{document.as_uri()}> ; "
        f"INSERT {{ ?s <urn:new> ?o }} WHERE {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    )
    assert (URIRef("urn:l"), URIRef("urn:l"), Literal(1)) in graph
    assert len(list(graph.triples((None, URIRef("urn:new"), None)))) == 4


def test_the_low_level_store_sends_no_requests(endpoint):
    store = Store()
    with pytest.raises(NotImplementedError, match="SERVICE"):
        store.query(f"SELECT * {{ SERVICE SILENT <{endpoint.address}> {{ ?s ?p ?o }} }}")
    with pytest.raises(NotImplementedError, match="SERVICE"):
        store.update(UPDATES[0].replace("{url}", endpoint.address))
    assert not endpoint.requests


def test_the_word_service_in_a_prefix_costs_nothing(monkeypatch):
    graph = Graph()
    graph.bind("service", "urn:service:")
    monkeypatch.setattr(Services, "of", None)
    assert not graph.query("ASK { ?s ?p ?o }").askAnswer


def test_the_word_service_elsewhere_asks_nothing(stored):
    graph = stored(Graph())
    graph.update('INSERT DATA { <urn:service> <urn:p> "SERVICE <urn:x> { }", "\\u0053" }')
    found = graph.query('SELECT ?service { ?service <urn:p> "SERVICE <urn:x> { }" }')
    assert [row.service for row in found] == [URIRef("urn:service")]


def test_the_keyword_in_any_case(endpoint, local):
    text = f"SELECT * {{ Service <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    assert len(local().query(text)) == 4


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
def test_an_opener_of_the_program_can_refuse_an_endpoint(endpoint, make):
    class Refuse(urllib.request.HTTPHandler):
        def http_open(self, request):
            raise PermissionError(request.full_url)

    before = urllib.request._opener
    urllib.request.install_opener(urllib.request.build_opener(Refuse))
    try:
        with pytest.raises(PermissionError):
            list(make().query(f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"))
    finally:
        urllib.request.install_opener(before)
    assert not endpoint.requests


def test_the_store_by_itself_asks_no_endpoint(endpoint):
    """Without its graph, the store runs an update as it is: SERVICE is then an explicit error."""
    graph = Graph().parse(data=HERE, format="turtle")
    graph.store.update("INSERT DATA { <urn:new> <urn:p> 1 }", {}, {}, graph.identifier)
    assert (URIRef("urn:new"), URIRef("urn:p"), Literal(1)) in graph
    before = set(graph)
    with pytest.raises(NotImplementedError, match="SERVICE"):
        graph.store.update(
            f"INSERT {{ ?s <urn:q> ?o }} WHERE {{ SERVICE <{endpoint.address}> {{ ?s ?p ?o }} }}",
            {},
            {},
            graph.identifier,
        )
    assert set(graph) == before
    assert not endpoint.requests


FORMULAS = """
@prefix : <urn:> .
:a :q 1 ; :says { :x :q 1 } . :b :q ?v . :c :q { :y :q 1 } . { :z :q 1 } :q 2 .
"""


@pytest.mark.parametrize("kind", [Graph, Dataset])
def test_formulas_and_variables_stay_here(endpoint, kind):
    """Their names, and the statements inside formulas, are nothing to an endpoint."""
    graph = kind().parse(data=FORMULAS, format="n3")
    service = f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }}"
    found = list(graph.query(f"SELECT * {{ ?s <urn:q> ?n . OPTIONAL {{ {service} }} }}"))
    assert len(found) == 5
    assert {(row.s, row.o) for row in found if row.o} == {
        (URIRef("urn:a"), Literal(10)),
        (URIRef("urn:a"), Literal(11)),
        (URIRef("urn:b"), Literal(20)),
    }
    assert {type(row.n) for row in found} == {Literal, Variable, QuotedGraph}
    ((_, query),) = endpoint.requests
    values = query[query.rindex("VALUES") :]
    assert sorted(re.findall("<urn:(.)>", values)) == ["a", "b", "c"]


def test_a_pattern_with_an_escape(endpoint, local):
    """Its place in the text is not the one that the parser counts."""
    query = "SELECT * { ?s <urn:\\u0071> ?n . SERVICE <{url}> { ?s <urn:\\u0070> ?o } }"
    found = local().query(query.replace("{url}", endpoint.address))
    assert solutions(found) == with_all_data_here(query)


def test_a_formula_as_an_initial_binding(endpoint):
    graph = Graph().parse(data=FORMULAS, format="n3")
    formula = graph.value(URIRef("urn:c"), Q)
    found = graph.query(
        f"SELECT * {{ ?s <urn:q> ?n . SERVICE SILENT <{endpoint.address}> {{ ?o <urn:p> 20 }} }}",
        initBindings={"n": formula},
    )
    assert [(row.s, row.n, row.o) for row in found] == [(URIRef("urn:c"), formula, URIRef("urn:b"))]


def test_a_document_with_formulas_in_an_update_with_service(endpoint, tmp_path):
    document = tmp_path / "a.n3"
    document.write_text(FORMULAS)
    graph = Graph()
    graph.update(
        f"LOAD <{document.as_uri()}> ; "
        f"INSERT {{ ?s <urn:new> ?o }} WHERE {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }} }}"
    )
    assert holds_formulas(graph)
    assert len(list(graph.triples((None, URIRef("urn:new"), None)))) == 4


def test_a_service_inside_a_service_goes_to_the_first_endpoint(endpoint, local):
    text = f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?o }}"
    query = f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:r> ?r . {text} }} }}"
    assert [row.o for row in local().query(query)] == [Literal(20)]
    # The second request is that of the first endpoint.
    assert text in endpoint.requests[0][1]


def test_answers_must_belong_to_the_services_of_the_statement():
    parsed = _number_services(parseQuery("SELECT * { SERVICE <urn:x> { ?s ?p ?o } }"))
    with pytest.raises(RuntimeError, match="urn:x got the answers of urn:y"):
        _with_answers(translateQuery(parsed).algebra, [(URIRef("urn:y"), [])])
    with pytest.raises(RuntimeError, match="could not get its answers"):
        _check_all_used([(URIRef("urn:x"), [])], set())
