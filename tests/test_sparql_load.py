"""``LOAD`` in SPARQL Update: web addresses and files, compared with RDFLib (ADR 0101)."""

import inspect
import logging
import signal
import subprocess
import sys
import threading
import time
import urllib.request
from contextlib import contextmanager
from http.client import HTTPException
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
import rdflib_turbo.graph
from rdflib import Literal, URIRef
from rdflib.graph import Dataset as ReferenceDataset
from rdflib.graph import Graph as ReferenceGraph
from rdflib.plugins import sparql
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Dataset, Graph, Store, StoreDataset, _formula_sparql
from rdflib_turbo._formulas import move_to_memory
from rdflib_turbo._load import LoadError
from rdflib_turbo._native import MAX_TRIPLE_TERM_DEPTH, TripleTermNestingError

RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"
DEFAULT = URIRef("urn:x-rdflib:default")
S, TARGET = URIRef("urn:s"), URIRef("urn:g")
P = URIRef("urn:p")
DOCUMENTS = {
    "a.ttl": "@prefix e: <urn:e:> . <relative> e:p 1, 'é' .",
    "a.nt": "<urn:s> <urn:p> <urn:o> .",
    "a.n3": "@prefix q: <urn:q:> . q:a = q:b .",
    "a.rdf": f'<rdf:RDF xmlns:rdf="{RDF}" xmlns:x="urn:x:"><rdf:Description rdf:about="r">'
    "<x:p>é</x:p></rdf:Description></rdf:RDF>",
    "a b.ttl": "<urn:s> <urn:p> 9 .",
    "a.jsonld": '{"@id": "urn:s", "urn:p": 1}',
    "a.trig": "<urn:g> { <urn:s> <urn:p> 2 }",
    "formula.n3": "@prefix e: <urn:e:> . e:a e:says { e:b e:c ?v } . <urn:s> <urn:p> 3 .",
    "bad.ttl": "<urn:half> <urn:p> 1 . <<<",
}
UPDATES = [
    "LOAD <{url}/a.ttl>",
    "LOAD <{url}/a.nt>",
    "LOAD <{url}/a.n3>",
    "LOAD <{url}/a%20b.ttl>",
    "LOAD <{url}/a.ttl> INTO GRAPH <urn:g>",
    "load silent <{url}/a.nt> into graph <urn:g>",
    "LOAD <{url}/a.ttl>; LOAD <{url}/a.ttl>",
    "LOAD <{url}/a.ttl>; LOAD <{url}/a.nt> INTO GRAPH <urn:g>",
    "LOAD <{url}/a.jsonld>",
    "LOAD <{url}/a.trig>",
    "LOAD <{url}/missing.ttl>",
    "LOAD SILENT <{url}/missing.ttl>",
    "LOAD <a.ttl>",
    "LOAD <{path}/a.nt>",
    "BASE <{url}/> LOAD <a.ttl>",
    "PREFIX f: <{url}/> LOAD f:a.ttl",
    "PREFIX f: <{url}/> LOAD f:a.ttl INTO GRAPH f:g",
]
PAIRS = [(ReferenceGraph, Graph), (ReferenceDataset, Dataset)]


@pytest.fixture
def folder(tmp_path, monkeypatch):
    for name, text in DOCUMENTS.items():
        (tmp_path / name).write_text(text, encoding="utf-8")
    monkeypatch.chdir(tmp_path)
    return tmp_path


def rows(graph):
    if isinstance(graph, (ReferenceDataset, Dataset)):
        return set(graph.quads())
    return set(graph)


def result(graph, update):
    """What an update leaves in a graph, with the prefixes, or the text of its error."""
    try:
        graph.update(update)
    except Exception as error:
        return str(error)
    return rows(graph), {prefix for prefix, _ in graph.namespaces()} & set("eqx")


@pytest.mark.parametrize(("reference", "turbo"), PAIRS)
@pytest.mark.parametrize("update", UPDATES)
def test_load_gives_the_graph_that_rdflib_gives(folder, reference, turbo, update):
    update = update.format(url=folder.as_uri(), path=folder.as_posix())
    assert result(turbo(), update) == result(reference(), update)


@pytest.mark.parametrize(("reference", "turbo"), PAIRS)
def test_rdf_xml_gives_its_statements_only(folder, reference, turbo):
    # RDFLib first reads the file as Turtle and keeps a statement of that attempt.
    update = f"LOAD <{(folder / 'a.rdf').as_uri()}>"
    ours, theirs = (result(make(), update)[0] for make in (turbo, reference))
    assert {row[:3] for row in ours} == {
        (URIRef(folder.as_uri() + "/r"), URIRef("urn:x:p"), Literal("é"))
    }
    assert ours < theirs


# RDFLib's Memory holds a graph with N3 formulas (ADR 0094). LOAD does not tell the difference.


@pytest.mark.parametrize("turbo", [Graph, Dataset])
@pytest.mark.parametrize("update", UPDATES)
def test_load_does_the_same_in_a_graph_with_formulas(folder, turbo, update):
    update = update.format(url=folder.as_uri(), path=folder.as_posix())
    graph = turbo().parse("formula.n3")
    formula = rows(graph)
    ordinary, found = result(turbo(), update), result(graph, update)
    if isinstance(ordinary, str):
        assert found == ordinary
        assert rows(graph) == formula
    else:
        assert found == (ordinary[0] | formula, ordinary[1] | {"e"})


@pytest.mark.parametrize(("reference", "turbo"), PAIRS)
@pytest.mark.parametrize("into", ["", "INTO GRAPH <urn:g>"])
def test_load_reads_formulas_into_an_ordinary_graph(folder, reference, turbo, into):
    seen = []
    for make in (reference, turbo):
        graph = make()
        if into and make in (ReferenceGraph, Graph):
            continue
        # RDFLib's INSERT DATA fails on a Dataset.
        graph.update(
            f"INSERT {{ <urn:z> <urn:p> 1 }} WHERE {{ }} ; LOAD <formula.n3> {into} ;"
            "INSERT { ?s <urn:found> ?o } WHERE { ?s <urn:p> ?o }"
        )
        [(_, _, formula, *name)] = [row for row in rows(graph) if row[0] == URIRef("urn:e:a")]
        ordinary = {row for row in rows(graph) if row[0] != URIRef("urn:e:a")}
        seen.append((ordinary, set(formula), name))
        if make is turbo:
            assert formula.store is graph.store
    assert len(seen) in (0, 2)
    assert seen[1:] == seen[:1]


def test_formulas_are_refused_where_the_store_cannot_move(folder):
    graph = Graph()
    with pytest.raises(NotImplementedError, match="explicit transaction"):
        with graph.transaction() as staged:
            staged.update("INSERT DATA { <urn:z> <urn:p> 1 } ; LOAD <formula.n3>")
    assert not len(graph)
    with Store(folder / "store") as store:
        dataset = StoreDataset(store=store)
        with pytest.raises(NotImplementedError, match="persistent"):
            dataset.update("INSERT DATA { <urn:z> <urn:p> 1 } ; LOAD <formula.n3>")
        assert not rows(dataset)


@pytest.mark.parametrize("moved", [False, True])
def test_an_update_that_fails_later_changes_nothing(folder, moved):
    dataset = Dataset()
    if moved:
        dataset.parse("formula.n3")
    dataset.graph(TARGET).add((S, P, Literal("before")))
    before, prefixes = rows(dataset), list(dataset.namespaces())
    for update in (
        "LOAD <a.n3> ; CREATE GRAPH <urn:new> ; CLEAR ALL ; DROP GRAPH <urn:missing>",
        "INSERT DATA { GRAPH <urn:new> { <urn:z> <urn:p> 1 } } ; DROP GRAPH <urn:missing>",
        "CLEAR NAMED ; CLEAR DEFAULT ; DROP GRAPH <urn:missing>",
        "DROP ALL ; DROP GRAPH <urn:missing>",
        "DELETE WHERE { ?s ?p ?o } ; DROP GRAPH <urn:missing>",
        "MOVE DEFAULT TO <urn:g> ; COPY <urn:g> TO <urn:new> ; DROP GRAPH <urn:missing>",
        "LOAD <formula.n3> INTO GRAPH <urn:other> ; DROP GRAPH <urn:missing>",
    ):
        with pytest.raises(RuntimeError, match="urn:missing"):
            dataset.update(update)
        assert (rows(dataset), list(dataset.namespaces())) == (before, prefixes)
        assert {graph.identifier for graph in dataset.graphs()} >= {TARGET}
        assert URIRef("urn:new") not in {graph.identifier for graph in dataset.graphs()}


@pytest.mark.parametrize("make", [Graph, Dataset])
def test_operations_run_in_the_order_of_the_request(folder, make):
    graph = make()
    graph.update(
        "INSERT DATA { <urn:z> <urn:p> 1 }; LOAD <a.nt>; LOAD SILENT <missing.ttl>;"
        "DELETE { ?s <urn:p> ?o } INSERT { ?s <urn:moved> ?o } WHERE { ?s <urn:p> ?o };"
        "LOAD <a.nt>; DELETE DATA { <urn:z> <urn:moved> 1 }"
    )
    assert {tuple(map(str, row[:3])) for row in rows(graph)} == {
        ("urn:s", "urn:moved", "urn:o"),
        ("urn:s", "urn:p", "urn:o"),
    }


@pytest.mark.parametrize("moved", [False, True])
@pytest.mark.parametrize("make", [Graph, Dataset])
@pytest.mark.parametrize(
    "update",
    [
        "LOAD <bad.ttl>",
        "INSERT DATA { <urn:z> <urn:p> 1 }; LOAD <missing.ttl>",
        "LOAD <a.nt>; LOAD <bad.ttl>",
        "DROP ALL; LOAD <a.nt>; LOAD <missing.ttl>",
    ],
)
def test_a_failed_load_leaves_the_graph_unchanged(folder, make, update, moved):
    graph = make()
    graph.add((S, P, Literal("before")))
    if moved:
        graph.parse("formula.n3")
    before = rows(graph)
    with pytest.raises(
        LoadError, match=r"Could not load .* as either RDF/XML, N3 or NTriples"
    ) as error:
        graph.update(update)
    assert error.value.__cause__ is not None
    assert rows(graph) == before
    graph.update("LOAD SILENT <bad.ttl>")
    assert rows(graph) == before


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
@pytest.mark.parametrize("load", [True, False])
def test_a_named_graph_needs_a_dataset(folder, monkeypatch, make, load):
    monkeypatch.setattr(sparql, "SPARQL_LOAD_GRAPHS", load)
    update = "LOAD {}<a.nt>" + (" INTO GRAPH <urn:g>" if load else "")
    graph = make()
    with pytest.raises(Exception, match="requiring a dataset"):
        graph.update(update.format(""))
    graph.update(update.format("SILENT "))
    assert not len(graph)


def test_load_into_one_graph_of_a_dataset(folder):
    dataset = Dataset()
    dataset.graph(TARGET).update("LOAD <a.nt>")
    assert set(dataset.quads()) == {(S, P, URIRef("urn:o"), TARGET)}


@pytest.mark.parametrize("make", [Graph, Dataset])
def test_load_takes_part_in_an_open_transaction(folder, make):
    graph = make()
    with graph.transaction() as staged:
        staged.add((S, P, Literal("mine")))
        staged.update("LOAD <a.nt>")
        assert len(staged) == 2
        assert not len(graph)
    assert len(graph) == 2
    with pytest.raises(LoadError), graph.transaction() as staged:
        staged.update("DROP ALL; LOAD <missing.ttl>")
    assert len(graph) == 2


@pytest.mark.parametrize(
    "update",
    ["load <a.nt>", "# load\nlOaD <a.nt>", "LOAD#\n<a.nt>"],
)
def test_load_is_found_however_it_is_written(folder, update):
    graph = Graph()
    graph.update(update)
    assert len(graph) == 1


@pytest.mark.parametrize("make", [Graph, Dataset])
def test_the_word_load_in_a_literal_loads_nothing(make):
    graph = make()
    graph.update('INSERT DATA { <urn:s> <urn:p> "LOAD <a.nt>", "a\\\\b" }')
    assert len(graph) == 2


@pytest.mark.parametrize("words", ["download", "payload", "LOAD", "schema:Service", "SERVICE { }"])
def test_a_word_in_a_statement_costs_no_second_parse(monkeypatch, words):
    """The engine itself says what a statement needs, in the one parse that it needs anyway."""
    graph = Graph()
    graph.bind("load", "urn:service:")
    monkeypatch.setattr(rdflib_turbo.graph, "SteppedUpdate", None)
    monkeypatch.setattr(rdflib_turbo.graph, "Services", None)
    graph.update(
        f'INSERT DATA {{ <urn:download> <urn:service> "{words}" }} # LOAD <a> SERVICE <b> {{ }}'
    )
    graph.update(f'INSERT {{ ?s ?p 2 }} WHERE {{ ?s ?p "{words}" }}')
    query = f'SELECT * {{ ?load <urn:service> "{words}" }}'
    assert len(graph.query(query)) == 1
    assert len(graph.query(prepareQuery(query))) == 1
    assert len(graph) == 2


def test_a_word_in_a_statement_copies_no_graph_with_formulas(monkeypatch):
    graph = Graph()
    move_to_memory(graph.store)
    monkeypatch.setattr(_formula_sparql, "Facts", None)
    graph.update('INSERT DATA { <urn:s> <urn:service> "load", "\\u0061" }')
    assert len(graph.query('SELECT * { ?s <urn:service> "load" }')) == 1


def test_the_low_level_store_refuses_to_load(folder):
    store = Store()
    for silent in ("", "SILENT "):
        update = f"INSERT DATA {{ <urn:s> <urn:p> 1 }}; LOAD {silent}<a.nt>"
        with pytest.raises(NotImplementedError, match="LOAD outside"):
            store.update(update)
        with pytest.raises(NotImplementedError, match="LOAD outside"), store.transaction() as txn:
            txn.update(update)
    assert len(store) == 0


@pytest.mark.parametrize("address", ["a b.ttl", "a{b}"])
def test_an_address_that_is_no_iri_is_an_error(address):
    with pytest.raises(ValueError):
        Graph().update(f"LOAD <{address}>")


@pytest.mark.parametrize("make", [ReferenceGraph, Graph])
def test_an_empty_address_is_the_working_directory(make):
    """As a relative address, so it is no document."""
    with pytest.raises(Exception, match="Could not load"):
        make().update("LOAD <>")


# Means to restrict what an update may read. RDFLib's security documentation names them.


@pytest.mark.parametrize("moved", [False, True])
def test_loading_can_be_turned_off(folder, monkeypatch, moved):
    dataset = Dataset()
    if moved:
        dataset.parse(data="<urn:f> <urn:f> { } .", format="n3")
        dataset.remove((URIRef("urn:f"), None, None))
    monkeypatch.setattr(sparql, "SPARQL_LOAD_GRAPHS", False)
    known = URIRef((folder / "a.nt").as_uri())
    dataset.graph(known).add((S, P, Literal("known")))
    dataset.update(f"LOAD <{known}>; LOAD <{folder.as_uri()}/a.ttl> INTO GRAPH <urn:g>")
    # The address names a graph of the dataset, whose statements go to the default graph.
    # RDFLib means to do the same, but fails on its own quads.
    assert {(o, g) for _, _, o, g in dataset.quads()} == {
        (Literal("known"), known),
        (Literal("known"), DEFAULT),
    }


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append((self.path, self.headers["Accept"]))
        body = DOCUMENTS.get(self.path[1:], "").encode()
        self.send_response(200 if body else 404)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


@pytest.fixture
def server():
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as result:
        result.requests = []
        result.url = f"http://127.0.0.1:{result.server_port}"
        thread = threading.Thread(target=result.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        yield result
        result.shutdown()
        thread.join()


@pytest.mark.parametrize("name", ["a.ttl", "a.nt", "a.n3", "missing"])
def test_the_requests_are_those_of_rdflib(server, name):
    seen = []
    for make in (ReferenceGraph, Graph):
        graph = make()
        graph.update(f"LOAD SILENT <{server.url}/{name}>")
        seen.append((set(graph), server.requests[:]))
        server.requests.clear()
    assert seen[1] == seen[0]
    assert seen[1][1]


def test_an_url_opener_of_the_program_decides(server, monkeypatch):
    class Refuse(urllib.request.HTTPHandler):
        def http_open(self, request):
            raise PermissionError(request.full_url)

    monkeypatch.setattr(urllib.request, "_opener", urllib.request.build_opener(Refuse))
    graph = Graph()
    with pytest.raises(LoadError) as error:
        graph.update(f"LOAD <{server.url}/a.nt>")
    assert isinstance(error.value.__cause__, PermissionError)
    assert not server.requests and not len(graph)


def opener_with(monkeypatch, error):
    class Fail(urllib.request.HTTPHandler):
        def http_open(self, request):
            raise error

    monkeypatch.setattr(urllib.request, "_opener", urllib.request.build_opener(Fail))


class Budget(Exception):
    """An error of the program."""


class OwnValueError(ValueError):
    """An error that the program derives from one of Python."""


OURS = [
    Budget,
    OwnValueError,
    AssertionError,
    KeyboardInterrupt,
    MemoryError,
    NotImplementedError,
    RecursionError,
    RuntimeError,
    TypeError,
]
THEIRS = [OSError, HTTPException, ValueError, UnicodeError]


needs_alarm = pytest.mark.skipif(not hasattr(signal, "setitimer"), reason="needs a timer")


@contextmanager
def budget(monkeypatch):
    """Raises an error of the program while an address takes long to answer."""

    class Slow(urllib.request.HTTPHandler):
        requests = 0

        def http_open(self, request):
            Slow.requests += 1
            signal.setitimer(signal.ITIMER_REAL, 0.05)
            time.sleep(10)

    def stop(number, frame):
        raise Budget("over")

    monkeypatch.setattr(urllib.request, "_opener", urllib.request.build_opener(Slow))
    before = signal.signal(signal.SIGALRM, stop)
    try:
        yield Slow
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, before)


def at_each_depth(call):
    """The results of a call with little stack left, and how often there was too little."""

    def deeper(left):
        return call() if left == 0 else deeper(left - 1)

    room = sys.getrecursionlimit() - len(inspect.stack(0))
    found, failed = [], 0
    for left in range(room - 150, room):
        try:
            found.append(deeper(left))
        except RecursionError:
            failed += 1
    return found, failed


@needs_alarm
@pytest.mark.parametrize("silent", ["", "SILENT "])
def test_a_time_budget_of_the_program_ends_a_load(monkeypatch, make_graph, silent):
    """RDFLib would ask for the next format, and could then load the document."""
    graph = make_graph()
    with budget(monkeypatch) as slow, pytest.raises(Budget):
        graph.update(f"LOAD {silent}<http://localhost:9/a>")
    assert slow.requests == 1


def test_little_stack_loads_the_document_or_gives_an_error(folder):
    def load():
        graph = Graph()
        graph.update("LOAD SILENT <a.nt>")
        return len(graph)

    whole = load()
    assert whole
    found, failed = at_each_depth(load)
    assert failed
    assert set(found) == {whole}


@pytest.mark.parametrize("silent", ["", "SILENT "])
@pytest.mark.parametrize("error", OURS)
def test_silent_hides_no_mistakes_and_limits_of_ours(monkeypatch, make_graph, error, silent):
    opener_with(monkeypatch, error("ours"))
    graph = make_graph()
    before = set(graph)
    with pytest.raises(error, match="ours"):
        graph.update(f"INSERT DATA {{ <urn:x> <urn:p> 1 }} ; LOAD {silent}<http://localhost:9/a>")
    assert set(graph) == before


@pytest.mark.parametrize("error", THEIRS)
def test_silent_hides_that_an_address_cannot_be_read(monkeypatch, make_graph, caplog, error):
    opener_with(monkeypatch, error("theirs"))
    graph = make_graph()
    with pytest.raises(LoadError):
        graph.update("LOAD <http://localhost:9/a>")
    with caplog.at_level(logging.WARNING, "rdflib_turbo"):
        graph.update("INSERT DATA { <urn:x> <urn:p> 1 } ; LOAD SILENT <http://localhost:9/a>")
    assert (URIRef("urn:x"), P, Literal(1)) in graph
    assert "LOAD SILENT <http://localhost:9/a> failed" in caplog.text
    assert "theirs" in caplog.text


ADDRESSES = [
    "http://localhost:99999/",
    "http://\u00e9..x/",
    "file:///a%00b",
    "data:x",
    "urn:x",
    "http:",
]


@pytest.mark.parametrize("address", ADDRESSES)
def test_silent_hides_an_address_that_no_library_can_read(make_graph, address):
    graph = make_graph()
    with pytest.raises(LoadError):
        graph.update(f"LOAD <{address}>")
    graph.update(f"LOAD SILENT <{address}>")
    assert not len(graph)


@pytest.fixture(params=["native", "formulas"])
def make_graph(request):
    def make():
        graph = Graph()
        if request.param == "formulas":
            move_to_memory(graph.store)
        return graph

    return make


@pytest.mark.parametrize("levels", [1, 100_000])
def test_a_document_with_too_deep_triple_terms_cannot_be_read(tmp_path, levels):
    depth = MAX_TRIPLE_TERM_DEPTH + levels
    term = "<<( <urn:s> <urn:p> " * depth + "1" + " )>>" * depth
    (tmp_path / "deep.nt").write_text(f"<urn:s> <urn:p> {term} .")
    address = (tmp_path / "deep.nt").as_uri()
    graph = Graph()
    with pytest.raises(LoadError) as error:
        graph.update(f"LOAD <{address}>")
    assert isinstance(error.value.__cause__, TripleTermNestingError)
    graph.update(f"LOAD SILENT <{address}>")
    assert not len(graph)


AUDITED = """
import sys
from rdflib_turbo import Graph
from rdflib_turbo._load import LoadError

def hook(event, args):
    if event == "urllib.Request" or (event == "open" and str(args[0]).endswith("a.nt")):
        raise PermissionError(event)

sys.addaudithook(hook)
for address in sys.argv[1:]:
    graph = Graph()
    try:
        graph.update(f"LOAD <{address}>")
    except LoadError as error:
        print(error.__cause__)
    graph.update(f"LOAD SILENT <{address}>")
    print(len(graph))
"""


def test_an_audit_hook_can_refuse_files_and_requests(folder, server):
    # In a process of its own, because an audit hook cannot be removed.
    addresses = [(folder / "a.nt").as_uri(), f"{server.url}/a.ttl"]
    output = subprocess.run(
        [sys.executable, "-c", AUDITED, *addresses],
        cwd=Path(folder),
        capture_output=True,
        text=True,
        check=True,
    )
    assert output.stdout.split() == ["open", "0", "urllib.Request", "0"]
    assert not server.requests


@pytest.mark.parametrize("make", [ReferenceDataset, Dataset])
def test_the_operations_around_a_load_search_all_graphs_with_default_union(folder, make):
    graph = make(default_union=True)
    graph.update(
        "LOAD <a.nt> INTO GRAPH <urn:g> ; "
        "INSERT { ?s <urn:found> ?o } WHERE { ?s <urn:p> ?o } ; "
        "LOAD <a.n3> INTO GRAPH <urn:g>"
    )
    found = URIRef("urn:found")
    assert set(graph.quads((None, found, None, None))) == {(S, found, URIRef("urn:o"), DEFAULT)}
    assert len(rows(graph)) == 3


def test_the_store_by_itself_loads_nothing(folder):
    """Without its graph, the store cannot read a document. SILENT does not hide that."""
    graph = Graph()
    graph.store.update("INSERT DATA { <urn:new> <urn:p> 1 }", {}, {}, graph.identifier)
    before = set(graph)
    assert len(before) == 1
    for silent in ("", "SILENT "):
        with pytest.raises(NotImplementedError, match="LOAD"):
            graph.store.update(f"LOAD {silent}<a.nt>", {}, {}, graph.identifier)
    assert set(graph) == before
