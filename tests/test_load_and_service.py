"""``LOAD`` and ``SERVICE`` with functions, prefixes, pickles and forks (ADRs 0096 and 0101).

Each expected result comes from the same work without LOAD (`Graph.parse`) or without SERVICE
(the same pattern over data that is here).
"""

import json
import os
import pickle
import subprocess
import sys
import textwrap
import threading
import urllib.request
from email.message import Message
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from urllib.error import HTTPError
from urllib.response import addinfourl

import pytest
from rdflib import Dataset as ReferenceDataset
from rdflib import Graph as ReferenceGraph
from rdflib import Literal, URIRef
from rdflib.plugins.sparql import CUSTOM_EVALS, operators, prepareQuery, prepareUpdate
from rdflib.plugins.sparql.operators import register_custom_function
from rdflib_turbo import Dataset, Graph, _sparql_text
from rdflib_turbo._formulas import holds_formulas
from rdflib_turbo._load import LoadError
from rdflib_turbo._service import ServiceError
from rdflib_turbo.graph import RDFLibStore

from .test_sparql_service import THERE, served, solutions

TWICE = URIRef("urn:f:twice")
DOCUMENT = "@prefix e: <urn:e:> . <relative> e:p 1 . <urn:a> <urn:p> 2 ."
FORMULA = "@prefix e: <urn:e:> . e:a e:says { e:b e:c ?v } . <urn:s> <urn:p> 3 ."


@pytest.fixture
def document(tmp_path):
    path = tmp_path / "a.ttl"
    path.write_text(DOCUMENT)
    return path.as_uri()


@pytest.fixture
def endpoint():
    with served(THERE) as endpoint:
        yield endpoint


@pytest.fixture(autouse=True)
def restored_tables():
    functions, evals = dict(operators._CUSTOM_FUNCTIONS), dict(CUSTOM_EVALS)
    yield
    for table, before in ((operators._CUSTOM_FUNCTIONS, functions), (CUSTOM_EVALS, evals)):
        table.clear()
        table.update(before)


def twice(value):
    return Literal(int(value) * 2)


def everything(graph):
    return set(graph.quads()) if isinstance(graph, (Dataset, ReferenceDataset)) else set(graph)


def here_and_there(query, here, **options):
    """The solutions if the data of the endpoint is a named graph of ours."""
    data = Dataset()
    data.parse(data=here, format="turtle")
    data.graph(URIRef("urn:there")).parse(data=THERE, format="turtle")
    return solutions(data.query(query.format("GRAPH <urn:there>"), **options))


STATEMENTS = {
    "query": "SELECT * { SERVICE <http://a.test/> { ?s <urn:p> ?o } }",
    "update": "INSERT { ?s <urn:got> ?o } WHERE { SERVICE <http://a.test/> { ?s <urn:p> ?o } }",
    "load": "LOAD <http://a.test/>",
}


@pytest.mark.parametrize("formulas", [False, True])
@pytest.mark.parametrize("kind", STATEMENTS)
def test_others_can_parse_while_a_server_takes_its_time(monkeypatch, kind, formulas):
    """Only one thread at a time may use RDFLib's parser, but nobody holds it for a server."""
    other = Graph().parse(data=FORMULA, format="n3")
    finished = []

    def work():
        # Nobody waits longer than some seconds for it, so look at the lock itself.
        assert _sparql_text.READING_SPARQL.acquire(blocking=False)
        _sparql_text.READING_SPARQL.release()
        other.update("INSERT DATA { <urn:x> <urn:y> 1 }")
        finished.append(len(other.query("SELECT * { <urn:x> <urn:y> ?o }")))

    class Waits(urllib.request.HTTPHandler):
        def http_open(self, request):
            thread = threading.Thread(target=work, daemon=True)
            thread.start()
            thread.join(60)
            headers = Message()
            loads = kind == "load"
            headers["Content-Type"] = "text/turtle" if loads else "application/sparql-results+json"
            answer = b'{"head": {"vars": ["s", "o"]}, "results": {"bindings": []}}'
            body = BytesIO(b"<urn:a> <urn:p> 1 ." if loads else answer)
            response = addinfourl(body, headers, request.full_url, 200)
            response.msg = "OK"
            return response

    monkeypatch.setattr(urllib.request, "_opener", urllib.request.build_opener(Waits))
    graph = Graph().parse(data=FORMULA if formulas else DOCUMENT, format="n3")
    (graph.query if kind == "query" else graph.update)(STATEMENTS[kind])
    assert finished == [1]


# Functions registered with RDFLib.

CALLS = [
    "SELECT * {{ ?s <urn:q> ?q {} {{ ?s <urn:p> ?p }} BIND(<urn:f:twice>(?p) AS ?t) }}",
    # The value that is sent depends on the function.
    "SELECT * {{ ?s <urn:q> ?v BIND(<urn:f:twice>(?v) AS ?t) FILTER(?t > 2) "
    "{} {{ ?s <urn:p> ?p }} }}",
    "SELECT ?s {{ ?s <urn:q> ?v {} {{ ?s <urn:p> ?p }} FILTER(<urn:f:twice>(?v) = 2) }}",
    "SELECT ?t (COUNT(*) AS ?n) {{ ?s <urn:q> ?v {} {{ ?s <urn:p> ?p }} }} "
    "GROUP BY (<urn:f:twice>(?v) AS ?t)",
]
HERE = "<urn:a> <urn:q> 1 . <urn:b> <urn:q> 2 . <urn:c> <urn:q> 3 ."


@pytest.mark.parametrize("call", CALLS)
def test_a_query_with_service_calls_registered_functions(endpoint, call):
    register_custom_function(TWICE, twice, override=True)
    expected = here_and_there(call, HERE)
    assert expected
    graph = Graph().parse(data=HERE, format="turtle")
    assert solutions(graph.query(call.format(f"SERVICE <{endpoint.address}>"))) == expected
    assert endpoint.requests


def test_an_update_with_service_calls_registered_functions(endpoint):
    register_custom_function(TWICE, twice, override=True)
    graph = Graph().parse(data=HERE, format="turtle")
    graph.update(
        "INSERT { ?s <urn:t> ?t } WHERE { ?s <urn:q> ?v "
        f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} BIND(<urn:f:twice>(?p) AS ?t) }}"
    )
    assert {(str(s), int(o)) for s, o in graph.subject_objects(URIRef("urn:t"))} == {
        ("urn:a", 20),
        ("urn:a", 22),
        ("urn:b", 40),
    }


INSERT = (
    "INSERT { ?s <urn:t> ?t } WHERE { ?s <urn:p> ?v FILTER(isNumeric(?v)) "
    "BIND(<urn:f:twice>(?v) AS ?t) }"
)


@pytest.mark.parametrize("make", [Graph, Dataset, lambda: Dataset(default_union=True)])
@pytest.mark.parametrize("before", [True, False])
def test_an_update_with_load_calls_registered_functions(document, make, before):
    register_custom_function(TWICE, twice, override=True)
    data = "<urn:s> <urn:p> 5 ."
    expected, graph = (make().parse(data=data, format="turtle") for _ in range(2))
    steps = [lambda: expected.parse(document), lambda: expected.update(INSERT)]
    for step in steps if before else reversed(steps):
        step()
    parts = [f"LOAD <{document}>", INSERT]
    graph.update("; ".join(parts if before else reversed(parts)))
    assert everything(graph) == everything(expected)
    assert (URIRef("urn:s"), URIRef("urn:t"), Literal(10)) in graph


def test_an_error_of_a_registered_function_undoes_the_load(document):
    def broken(value):
        raise ZeroDivisionError("on purpose")

    register_custom_function(TWICE, broken, override=True)
    graph = Graph()
    with pytest.raises(ZeroDivisionError, match="on purpose"):
        graph.update(f"LOAD <{document}>; {INSERT}")
    assert len(graph) == 0


def test_a_transaction_with_service_calls_registered_functions(endpoint):
    register_custom_function(TWICE, twice, override=True)
    service = f"SERVICE <{endpoint.address}>"
    graph = Graph().parse(data=HERE, format="turtle")
    with graph.transaction() as open_graph:
        for call in CALLS:
            found = solutions(open_graph.query(call.format(service)))
            assert found == here_and_there(call, HERE)
        open_graph.update(
            f"INSERT {{ ?s <urn:t> ?t }} WHERE {{ ?s <urn:q> ?v BIND(<urn:f:twice>(?v) AS ?t) "
            f"{service} {{ ?s <urn:p> 20 }} }}"
        )
    assert set(graph.subject_objects(URIRef("urn:t"))) == {(URIRef("urn:b"), Literal(4))}


@pytest.mark.parametrize("staged", [False, True])
@pytest.mark.parametrize("place", ["before", "after"])
def test_an_error_of_a_registered_function_ends_a_service(endpoint, staged, place):
    def broken(value):
        raise ZeroDivisionError("on purpose")

    register_custom_function(TWICE, broken, override=True)
    graph = Graph().parse(data=HERE, format="turtle")
    before = set(graph)
    variable = "?q" if place == "before" else "?p"
    where = (
        f"{{ ?s <urn:q> ?q SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} "
        f"FILTER(<urn:f:twice>({variable}) > 2) }}"
    )
    for run in (
        lambda target: target.query(f"SELECT * {where}"),
        lambda target: target.update(f"INSERT {{ ?s <urn:t> ?p }} WHERE {where}"),
    ):
        with pytest.raises(ZeroDivisionError, match="on purpose"):
            if staged:
                with graph.transaction() as target:
                    run(target)
            else:
                run(graph)
        assert set(graph) == before
    assert bool(endpoint.requests) == (place == "after")


@pytest.fixture(params=["raw", "evals"])
def only_rdflib(request):
    """Something of RDFLib that only its own engine can call."""
    if request.param == "raw":
        register_custom_function(TWICE, lambda part, row: Literal(7), override=True, raw=True)
    else:

        def never(context, part):
            raise NotImplementedError

        CUSTOM_EVALS["mine"] = never
        register_custom_function(TWICE, lambda value: Literal(7), override=True)


@pytest.mark.parametrize("make", [Graph, Dataset])
@pytest.mark.parametrize("data", [HERE, HERE + FORMULA])
@pytest.mark.parametrize("silent", ["", "SILENT"])
def test_a_service_beside_what_only_rdflib_can_run_is_refused(
    endpoint, only_rdflib, make, data, silent
):
    graph = make().parse(data=data, format="n3")
    before = everything(graph)
    # RDFLib's own parser never ends for a SERVICE inside a SERVICE.
    address = f"<{endpoint.address}>"
    where = (
        f"{{ ?s <urn:q> ?q SERVICE {silent} {address} "
        f"{{ ?s <urn:p> 20 SERVICE {address} {{ ?s <urn:p> 20 }} }} "
        "BIND(<urn:f:twice>(?q) AS ?t) }"
    )
    with pytest.raises(NotImplementedError, match="SERVICE does not work together with"):
        graph.query(f"SELECT ?s ?t {where}")
    with pytest.raises(NotImplementedError, match="SERVICE does not work together with"):
        graph.update(f"INSERT {{ ?s <urn:t> ?t }} WHERE {where}")
    assert not endpoint.requests
    assert everything(graph) == before


@pytest.mark.parametrize("make", [Graph, Dataset])
@pytest.mark.parametrize("text", [DOCUMENT, FORMULA])
@pytest.mark.parametrize("prefix", ["", "PREFIX service: <urn:service:> "])
def test_a_load_beside_what_only_rdflib_can_run(tmp_path, only_rdflib, make, text, prefix):
    path = tmp_path / "document.n3"
    path.write_text(text)
    graph = make()
    graph.update(f"{prefix}LOAD <{path.as_uri()}>; {INSERT}")
    assert Literal(7) in set(graph.objects(None, URIRef("urn:t")))
    assert holds_formulas(graph) == (text is FORMULA)


@pytest.mark.parametrize("staged", [False, True])
def test_a_failed_load_beside_what_only_rdflib_can_run_changes_nothing(
    tmp_path, only_rdflib, staged
):
    graph = Graph().parse(data=HERE, format="turtle")
    before = set(graph)
    update = f"DELETE WHERE {{ ?s ?p ?o }}; {INSERT}; LOAD <{(tmp_path / 'none').as_uri()}>"
    with pytest.raises(Exception, match="none"):
        if staged:
            with graph.transaction() as target:
                target.update(update)
        else:
            graph.update(update)
    assert set(graph) == before


# A prepared query runs from its text.


@pytest.mark.parametrize("data", [HERE, HERE + FORMULA])
def test_a_changed_algebra_is_not_ignored(endpoint, data):
    graph = Graph().parse(data=data, format="n3")
    source = (
        "PREFIX e: <urn:e:> SELECT ?s ?p { ?s <urn:q> ?v "
        "FILTER(STR(?v) != 'x' && NOT EXISTS { ?s e:none/e:none* [] }) "
        f"SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} }} LIMIT 9"
    )
    query = prepareQuery(source)
    expected = solutions(graph.query(source))
    assert expected
    for _ in range(2):
        assert solutions(graph.query(query)) == expected
    requests = len(endpoint.requests)
    query.algebra.p["length"] = 1
    with pytest.raises(NotImplementedError, match="algebra of this prepared statement"):
        graph.query(query)
    assert len(endpoint.requests) == requests
    query.algebra.p["length"] = 9
    assert solutions(graph.query(query)) == expected


def test_rdflibs_own_graph_does_not_ask_for_a_changed_algebra(endpoint):
    graph = ReferenceGraph(store=RDFLibStore()).parse(data=HERE, format="turtle")
    query = prepareQuery(f"SELECT * {{ SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} }}")
    query.algebra["PV"] = []
    with pytest.raises(ServiceError, match="algebra of this prepared statement"):
        graph.query(query)
    assert not endpoint.requests


def test_a_prepared_update_with_a_changed_algebra(endpoint):
    graph = Graph().parse(data=HERE + FORMULA, format="n3")
    before = set(graph)
    update = prepareUpdate(
        "INSERT { ?s <urn:t> _:new } WHERE "
        f"{{ ?s <urn:q> ?v SERVICE <{endpoint.address}> {{ ?s <urn:p> 20 }} }}"
    )
    where = update.algebra[0]["where"]
    update.algebra[0]["where"] = where.p1
    with pytest.raises(NotImplementedError, match="algebra of this prepared statement"):
        graph.update(update)
    assert set(graph) == before
    assert not endpoint.requests
    update.algebra[0]["where"] = where
    graph.update(update)
    assert set(graph.subjects(URIRef("urn:t"))) == {URIRef("urn:b")}


# What is opened.


@pytest.fixture
def redirects():
    """A server that sends each request on. The path has the status and the address."""
    seen = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            status, _, address = self.path.lstrip("/").partition("/")
            seen.append(self.path)
            self.send_response(int(status))
            self.send_header("Location", address)
            self.end_headers()

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            self.do_GET()

        def log_message(self, *arguments):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}", seen
    server.shutdown()
    thread.join()
    server.server_close()


@pytest.mark.parametrize(
    "statement", ["LOAD <{}>", "INSERT { ?s ?p ?o } WHERE { SERVICE <{}> {} }"]
)
def test_a_redirect_never_opens_a_file(redirects, document, statement):
    address, seen = redirects
    graph = Graph()
    source = statement.replace("<{}>", f"<{address}/302/{document}>")
    with pytest.raises((LoadError, HTTPError)) as failure:
        graph.update(source.replace("{} }", "{ ?s ?p ?o } }"))
    assert "is not allowed" in str(failure.value.__cause__ or failure.value)
    assert seen
    assert len(graph) == 0


# Relative names.


def test_a_relative_name_here_does_not_disturb_the_other_rows(endpoint):
    graph = Graph().parse(data=HERE, format="turtle")
    graph.add((URIRef("relative"), URIRef("urn:q"), Literal(9)))
    rows = graph.query(
        f"SELECT ?s ?p {{ ?s <urn:q> ?q SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} }}"
    )
    assert {(str(s), int(p)) for s, p in rows} == {("urn:a", 10), ("urn:a", 11), ("urn:b", 20)}


def test_a_relative_name_in_the_query_means_the_name_in_the_graph(endpoint):
    graph = Graph()
    graph.add((URIRef("relative"), URIRef("urn:q"), URIRef("urn:a")))
    pattern = "SELECT ?s {{ <relative> <urn:q> ?s {} }}"
    ordinary = solutions(graph.query(pattern.format("")))
    service = f"SERVICE <{endpoint.address}> {{ ?s <urn:p> 10 }}"
    assert ordinary
    assert solutions(graph.query(pattern.format(service))) == ordinary


@pytest.mark.parametrize("before", ["", "BASE <http://example.org/> "])
def test_relative_names_beside_a_load_are_those_of_an_ordinary_update(document, before):
    other = "INSERT DATA { <relative> <urn:q> <#x> }"
    expected, graph = Graph(), Graph()
    expected.parse(document)
    expected.update(before + other)
    graph.update(f"{before}LOAD <{document}>; {other}")
    assert everything(graph) == everything(expected)


# Prefixes.


@pytest.mark.parametrize("bound", [None, "urn:e:", "urn:mine:"])
@pytest.mark.parametrize(
    ("reference", "turbo"), [(ReferenceGraph, Graph), (ReferenceDataset, Dataset)]
)
def test_a_load_binds_the_prefixes_that_rdflib_binds(document, reference, turbo, bound):
    found = []
    for make in (reference, turbo):
        graph = make()
        if bound:
            graph.bind("e", bound)
        graph.update(f"LOAD <{document}>")
        found.append({str(prefix): str(name) for prefix, name in graph.namespaces()})
    assert found[1] == found[0]


def test_a_service_gets_the_prefix_that_the_graph_has(endpoint):
    graph = Graph().parse(data=HERE, format="turtle")
    graph.bind("mine", "urn:")
    rows = graph.query(
        f"SELECT ?p {{ ?s mine:q 2 SERVICE <{endpoint.address}> {{ ?s mine:p ?p }} }}"
    )
    assert [int(row.p) for row in rows] == [20]


# Updates stay out of graphs that they do not name.


@pytest.mark.parametrize("union", [False, True])
@pytest.mark.parametrize(
    "other",
    [
        "DELETE { ?s <urn:p> ?o } WHERE { ?s <urn:p> ?o }",
        "DELETE WHERE { ?s <urn:p> ?o }",
        "DELETE { GRAPH ?g { ?s ?p ?o } } WHERE { GRAPH ?g { ?s ?p ?o } "
        "{ BIND(<urn:one> AS ?g) } }",
        "WITH <urn:one> DELETE { ?s ?p ?o } INSERT { ?s <urn:new> ?o } WHERE { ?s ?p ?o }",
    ],
)
def test_the_operations_beside_a_load_change_the_same_graphs(document, union, other):
    def make():
        data = Dataset(default_union=union)
        for name in ("urn:one", "urn:two"):
            data.graph(URIRef(name)).add((URIRef("urn:s"), URIRef("urn:p"), Literal(name)))
        return data

    expected, graph = make(), make()
    expected.parse(document)
    expected.update(other)
    graph.update(f"LOAD <{document}>; {other}")
    assert everything(graph) == everything(expected)


# Pickling.


@pytest.mark.parametrize("make", [Graph, Dataset])
@pytest.mark.parametrize("text", [DOCUMENT, FORMULA])
def test_a_graph_with_a_loaded_document_can_be_pickled(tmp_path, make, text):
    path = tmp_path / "document.n3"
    path.write_text(text)
    graph = make()
    graph.update(f"LOAD <{path.as_uri()}>")
    again = pickle.loads(pickle.dumps(graph))
    assert len(again) == len(graph) > 0
    assert dict(again.namespaces()) == dict(graph.namespaces())
    path.write_text("<urn:later> <urn:p> 1 .")
    again.update(f"LOAD <{path.as_uri()}>")
    assert (URIRef("urn:later"), URIRef("urn:p"), Literal(1)) in again
    assert len(again) == len(graph) + 1


def test_a_pickled_graph_can_ask_a_service(endpoint):
    graph = pickle.loads(pickle.dumps(Graph().parse(data=HERE, format="turtle")))
    result = graph.query(
        f"CONSTRUCT {{ ?s <urn:p> ?p }} "
        f"{{ ?s <urn:q> 2 SERVICE <{endpoint.address}> {{ ?s <urn:p> ?p }} }}"
    ).graph
    expected = {(URIRef("urn:b"), URIRef("urn:p"), Literal(20))}
    assert set(result) == expected
    assert set(pickle.loads(pickle.dumps(result))) == expected


# A forked child.

FORKED = """
import json, os, signal, sys, threading
from rdflib_turbo import Dataset, Graph
address, document, inherit = json.loads(sys.argv[1])
query = f"SELECT ?p {{ ?s <urn:q> 2 SERVICE <{address}> {{ ?s <urn:p> ?p }} }}"

def work(graph):
    graph.update(f"LOAD <{document}>; INSERT DATA {{ <urn:b> <urn:q> 2 }}")
    assert (len(graph), [int(row.p) for row in graph.query(query)]) == (3, [20]), len(graph)

parents = Graph()
work(parents)
threads = [threading.Thread(target=work, args=(Graph(),)) for _ in range(4)]
for thread in threads: thread.start()
for thread in threads: thread.join()
for _ in range(3):
    process = os.fork()
    if not process:
        signal.alarm(20)
        code = 1
        try:
            work(parents if inherit else Graph())
            code = 0
        except BaseException as error:
            print(repr(error), file=sys.stderr, flush=True)
        finally:
            os._exit(code)
    assert os.waitpid(process, 0)[1] == 0
"""


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
@pytest.mark.parametrize("inherit", [False, True])
def test_a_forked_child_loads_and_asks(endpoint, document, inherit):
    # macOS asks a system service for its proxies, which a forked child may not do.
    environment = {**os.environ, "no_proxy": "*"}
    ran = subprocess.run(
        [
            *(sys.executable, "-W", "ignore", "-c", textwrap.dedent(FORKED)),
            json.dumps([endpoint.address, document, inherit]),
        ],
        capture_output=True,
        text=True,
        timeout=120,
        env=environment,
    )
    assert ran.returncode == 0, ran.stderr
