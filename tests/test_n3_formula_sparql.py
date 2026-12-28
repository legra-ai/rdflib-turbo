"""SPARQL on graphs with N3 formulas (ADR 0094)."""

import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from types import SimpleNamespace

import pytest
from rdflib import Literal, URIRef
from rdflib.graph import Dataset as RDFLibDataset
from rdflib.graph import Graph as RDFLibGraph
from rdflib.plugins.sparql import prepareQuery, prepareUpdate
from rdflib_turbo import Dataset, Graph
from rdflib_turbo._formulas import holds_formulas

TRIPLES = "<urn:a> <urn:p> 0 ."
# One statement is in all three graphs.
QUADS = (
    TRIPLES
    + "<urn:s> <urn:p> 7 . <urn:g> { <urn:b> <urn:p> 1 . <urn:s> <urn:p> 7 }"
    + "<urn:h> { <urn:c> <urn:p> 2 . <urn:s> <urn:p> 7 }"
)
FORMULA = "<urn:f> <urn:says> { <urn:x> <urn:y> 3 } ."
SERVICES = (
    "SELECT * {{ SERVICE {place} {{ ?s ?p ?o }} }}",
    "SELECT * {{ SERVICE ?place {{ ?s ?p ?o }} }}",
    "ASK {{ ?s ?p ?o OPTIONAL {{ {{ SELECT * {{ SERVICE {place} {{ ?s ?p ?o }} }} }} }} }}",
    "SELECT * {{ ?s ?p ?o FILTER EXISTS {{ SERVICE {place} {{ ?s ?p ?o }} }} }}",
    "SELECT * {{ {{ ?s ?p ?o }} UNION {{ GRAPH ?g {{ SERVICE {place} {{ ?s ?p ?o }} }} }} }}",
)
PATTERN = "{ ?s <urn:p> ?o }"
IN_GRAPH = "{ GRAPH ?g { ?s <urn:p> ?o } }"
QUERIES = (
    f"SELECT ?s ?o FROM <urn:g> {PATTERN}",
    f"SELECT ?s ?o FROM <urn:g> FROM <urn:h> {PATTERN}",
    f"SELECT ?s ?o FROM <urn:none> {PATTERN}",
    f"SELECT ?s ?o FROM NAMED <urn:g> {PATTERN}",
    f"SELECT ?s ?o ?g FROM NAMED <urn:g> {IN_GRAPH}",
    f"SELECT ?s ?o ?g FROM <urn:g> FROM NAMED <urn:h> {{ {PATTERN} UNION {IN_GRAPH} }}",
)
CYCLE = "<urn:1> <urn:p> <urn:2> . <urn:2> <urn:p> <urn:1>"
NAMES = ("<urn:g>", "<urn:h>", "<urn:none>", "DEFAULT")
WHOLE = ("GRAPH <urn:g>", "GRAPH <urn:none>", "DEFAULT", "NAMED", "ALL")
IN_G = "{ GRAPH <urn:g> { ?s <urn:p> ?o } }"
DATA = (
    "<urn:i> <urn:p> 9",
    "<urn:a> <urn:p> 0",
    "<urn:b> <urn:p> 1",
    "<urn:s> <urn:p> 7",
    "GRAPH <urn:g> { <urn:s> <urn:p> 7 }",
    "GRAPH <urn:new> { <urn:i> <urn:p> 9 }",
    "<urn:s> <urn:p> 7 . GRAPH <urn:g> { <urn:b> <urn:p> 1 }",
)
USING = (
    "",
    "USING <urn:g>",
    "USING <urn:none>",
    "USING <urn:g> USING <urn:h>",
    "USING NAMED <urn:g>",
    "USING <urn:h> USING NAMED <urn:g>",
)
CHANGES = (
    "INSERT { ?s <urn:q> ?o }",
    "DELETE { ?s <urn:p> ?o }",
    "DELETE { ?s <urn:p> ?o } INSERT { ?none <urn:q> 1 . ?s <urn:q> ?o }",
    "DELETE { GRAPH <urn:h> { ?s <urn:p> ?o } } INSERT { GRAPH <urn:new> { ?s <urn:q> ?o } }",
    "DELETE { GRAPH ?g { ?s <urn:p> ?o } } INSERT { GRAPH ?g { ?s <urn:q> ?o } }",
)
UPDATES = {
    **{
        verb: [f"{verb} {silent}{graphs}" for silent in ("", "SILENT ") for graphs in WHOLE]
        for verb in ("CLEAR", "DROP")
    },
    **{
        verb: [
            f"{verb} {silent}{source} TO {target}"
            for silent in ("", "SILENT ")
            for source in NAMES
            for target in NAMES
        ]
        for verb in ("ADD", "COPY", "MOVE")
    },
    "CREATE": [
        f"CREATE {silent}GRAPH {name}"
        for silent in ("", "SILENT ")
        for name in ("<urn:g>", "<urn:n>")
    ],
    "DATA": [f"{verb} DATA {{ {data} }}" for verb in ("INSERT", "DELETE") for data in DATA],
    "DELETE WHERE": [
        f"DELETE WHERE {pattern}"
        for pattern in (
            PATTERN,
            IN_G,
            IN_GRAPH,
            "{ ?s <urn:p> 7 }",
            f"{{ ?s <urn:p> ?o . {IN_G[1:]}",
        )
    ],
    **{
        f"{graph}WHERE": [
            f"{graph}{change} {using} WHERE {pattern}"
            for change in CHANGES
            for using in USING
            for pattern in (PATTERN, IN_G, IN_GRAPH)
        ]
        for graph in ("", "WITH <urn:g> ", "WITH <urn:none> ")
    },
    # RDFLib deletes and inserts for each solution in turn, and so loses statements.
    "SWAP": [
        f"{graph}DELETE {{ ?a <urn:p> ?b }} INSERT {{ ?b <urn:p> ?a }} WHERE {{ ?a <urn:p> ?b }}"
        for graph in (
            f"INSERT DATA {{ {CYCLE} }} ; ",
            f"INSERT DATA {{ GRAPH <urn:g> {{ {CYCLE} }} }} ; WITH <urn:g> ",
        )
    ],
    "NOT RDF": [
        f"INSERT {template} WHERE {PATTERN}"
        for template in (
            "{ ?o <urn:q> ?s }",
            "{ ?s ?o 1 }",
            "{ GRAPH ?o { ?s <urn:q> 1 } }",
            "{ ?s <urn:q> ?none }",
        )
    ],
    "SEVERAL": [
        "INSERT DATA { <urn:i> <urn:p> 5 } ; WITH <urn:g> INSERT { ?s ?p ?o } "
        "USING <urn:h> WHERE { ?s ?p ?o } ; CLEAR DEFAULT",
    ],
}
# A pattern outside GRAPH finds the statements of all graphs with default_union, as in
# RDFLib. RDFLib's DELETE WHERE also deletes them from all graphs: here it does not.
IN_UNION = {
    **{f"{change}  WHERE {PATTERN}": None for change in CHANGES[:4] if change != CHANGES[1]},
    UPDATES["DELETE WHERE"][-1]: (
        [
            ("urn:a", "urn:p", "0", "urn:x-rdflib:default"),
            ("urn:c", "urn:p", "2", "urn:h"),
            ("urn:s", "urn:p", "7", "urn:h"),
        ],
        False,
    ),
}


def made(kind, moved, union=False):
    graph = kind(default_union=True) if union else kind()
    graph.parse(data=TRIPLES if kind in (RDFLibGraph, Graph) else QUADS, format="trig")
    if moved:
        graph.parse(data=FORMULA, format="n3")
        assert kind in (RDFLibGraph, RDFLibDataset) or holds_formulas(graph)
    return graph


def statements(graph):
    quads = graph.quads() if isinstance(graph, RDFLibDataset) else graph
    return sorted(tuple(map(str, row)) for row in quads if str(row[1]) != "urn:says")


@pytest.fixture
def elsewhere(tmp_path):
    """The names of a local address and a file, and the requests to the address."""
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"<urn:r> <urn:r> <urn:r> .")

        do_POST = do_GET

        def log_message(self, *arguments):
            pass

    file = tmp_path / "data.ttl"
    file.write_text("<urn:r> <urn:r> <urn:r> .")
    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        yield SimpleNamespace(
            place=f"<http://127.0.0.1:{server.server_port}/data>",
            file=f"<{file.as_uri()}>",
            requests=requests,
        )
        server.shutdown()
        thread.join()


@pytest.mark.parametrize("kind", [RDFLibGraph, Graph, RDFLibDataset, Dataset])
def test_load_reads_an_address_or_a_file(elsewhere, kind):
    for place in (elsewhere.place, elsewhere.file):
        for silent in ("", "SILENT "):
            graph = made(kind, True)
            graph.update(f"LOAD {silent}{place}")
            assert ("urn:r", "urn:r", "urn:r") in {row[:3] for row in statements(graph)}
            assert len(statements(graph)) == len(statements(made(kind, True))) + 1
    assert elsewhere.requests == ["/data", "/data"]


@pytest.mark.parametrize("kind", [RDFLibDataset, Dataset])
def test_load_into_a_graph(elsewhere, kind):
    graph = made(kind, True)
    graph.update(f"LOAD {elsewhere.file} INTO GRAPH <urn:g>")
    assert ("urn:r", "urn:r", "urn:r", "urn:g") in statements(graph)


@pytest.mark.parametrize("kind", [Graph, Dataset])
def test_a_document_that_cannot_be_loaded_changes_nothing(tmp_path, kind):
    file = tmp_path / "wrong.ttl"
    file.write_text("<urn:r> <urn:r> <urn:r> . wrong")
    graph = made(kind, True)
    before = statements(graph)
    for place in (file, tmp_path / "none.ttl"):
        with pytest.raises(Exception, match="Could not load"):
            graph.update(f"LOAD <{place.as_uri()}>")
        graph.update(f"LOAD SILENT <{place.as_uri()}>")
    assert statements(graph) == before


@pytest.mark.parametrize("query", SERVICES)
def test_a_service_is_refused(elsewhere, query):
    query = query.format(place=elsewhere.place)
    for graph in (made(Graph, True), made(Dataset, True)):
        for asked in (query, query.replace("SERVICE", "SERVICE SILENT")):
            with pytest.raises(RuntimeError, match="SERVICE"):
                graph.query(asked)
    assert not elsewhere.requests


@pytest.mark.parametrize("moved", [False, True])
@pytest.mark.parametrize("kind", [Graph, Dataset])
def test_no_service_is_asked(elsewhere, kind, moved):
    graph = made(kind, moved)
    before = statements(graph)
    pattern = "{{ SERVICE {place} {{ ?s ?p ?o }} }}".format(place=elsewhere.place)
    with pytest.raises(RuntimeError):
        list(graph.query(f"SELECT * {pattern}"))
    with pytest.raises(RuntimeError):
        graph.update(f"INSERT {{ ?s ?p 1 }} WHERE {pattern}")
    assert statements(graph) == before
    assert not elsewhere.requests


@pytest.mark.parametrize("moved", [False, True])
def test_a_named_place_that_is_no_graph_of_the_dataset_is_empty(elsewhere, moved):
    graph = made(Dataset, moved)
    before = statements(graph)
    for place in (elsewhere.place, elsewhere.file):
        assert not list(graph.query(f"SELECT * FROM {place} {{ ?s ?p ?o }}"))
        named = f"SELECT * FROM NAMED {place} {{ GRAPH ?g {{ ?s ?p ?o }} }}"
        assert not list(graph.query(named))
        graph.update(f"INSERT {{ ?s <urn:q> 1 }} USING {place} WHERE {{ ?s ?p ?o }}")
        update = "INSERT {{ ?s <urn:q> 1 }} USING NAMED {} WHERE {{ GRAPH ?g {{ ?s ?p ?o }} }}"
        graph.update(update.format(place))
    assert statements(graph) == before
    assert not elsewhere.requests


@pytest.mark.parametrize("query", QUERIES)
def test_queries_find_what_the_native_engine_finds(query):
    native, moved = (
        sorted(tuple(str(row[name]) for name in "so") for row in made(Dataset, moved).query(query))
        for moved in (False, True)
    )
    assert moved == native


def changed(update, *made_with):
    """The statements after an update, and whether it raised."""
    graph = made(*made_with)
    try:
        graph.update(update)
    except Exception:
        return statements(graph), True
    return statements(graph), False


@pytest.mark.parametrize("union", [False, True])
@pytest.mark.parametrize("updates", UPDATES.values(), ids=UPDATES)
def test_updates_change_what_the_native_engine_changes(updates, union):
    for update in updates:
        expected = changed(update, Dataset, False, union)
        found = changed(update, Dataset, True, union)
        if union and update in IN_UNION:
            assert found != expected, update
            expected = IN_UNION[update] or changed(update, RDFLibDataset, True, union)
        assert found == expected, update


@pytest.mark.parametrize("moved", [False, True])
def test_a_blank_node_of_a_template_is_the_same_in_all_graphs(moved):
    graph = made(Dataset, moved)
    graph.update(
        "INSERT { ?s <urn:q> _:n . GRAPH <urn:g> { _:n <urn:r> ?o } } WHERE { ?s <urn:p> ?o }"
    )
    named = {node for _, _, node, _ in graph.quads((None, URIRef("urn:q"), None, None))}
    assert named
    assert named == {node for node, *_ in graph.quads((None, URIRef("urn:r"), None, None))}


def test_a_processor_of_the_caller_is_used():
    graph = made(Dataset, True)
    for refused in (graph, made(Graph, True)):
        with pytest.raises(Exception, match="other"):
            refused.query("ASK {}", processor="other")
        with pytest.raises(Exception, match="other"):
            refused.update("CLEAR ALL", processor="other")
    assert statements(graph)


def test_prepared_queries_and_updates_are_checked_too():
    pattern = "{ SERVICE <http://127.0.0.1:9/> { ?s ?p ?o } }"
    graph = made(Dataset, True)
    with pytest.raises(RuntimeError, match="SERVICE"):
        graph.query(prepareQuery(f"ASK {pattern}"))
    assert list(
        graph.query(prepareQuery("SELECT ?o { ?s <urn:p> ?o }"), initBindings={"o": Literal(0)})
    )
    with pytest.raises(RuntimeError, match="SERVICE"):
        graph.update(prepareUpdate(f"CLEAR ALL ; INSERT {{ ?s ?p ?o }} WHERE {pattern}"))
    graph.update(prepareUpdate("INSERT { ?s <urn:q> ?o } WHERE { ?s <urn:p> ?o }"))
    assert ("urn:a", "urn:q", "0", "urn:x-rdflib:default") in statements(graph)


def test_removing_named_graphs_keeps_the_statements_of_formulas():
    graph = made(Dataset, True)
    graph.update("CLEAR NAMED ; DROP NAMED")
    ((_, _, formula),) = graph.triples((None, URIRef("urn:says"), None))
    assert len(formula) == 1
    for update in ("CLEAR ALL", "DROP ALL"):
        graph = made(Dataset, True)
        graph.update(update)
        assert not any(map(len, graph.graphs()))
