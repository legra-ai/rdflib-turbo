"""Documents from a web address, with a local server, compared with RDFLib."""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from itertools import product
from urllib.error import HTTPError

import pytest
from rdflib.graph import Graph as ReferenceGraph
from rdflib.plugin import PluginException
from rdflib_turbo import Dataset, Graph

NT = '<urn:s> <urn:p> "é" .'
XML = (
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:e="urn:">'
    '<rdf:Description rdf:about="urn:s"><e:p>é</e:p></rdf:Description></rdf:RDF>'
)
BODIES = {
    "nt": NT,
    "ttl": '@prefix e: <urn:> . e:s e:p "é" .',
    "xml": XML,
    "json": json.dumps({"@id": "urn:s", "urn:p": "é"}, ensure_ascii=False),
}
TYPES = {
    "text/turtle": "ttl",
    "text/turtle; charset=utf-8": "ttl",
    "text/n3": "ttl",
    "application/n-triples": "nt",
    "application/n-quads": "nt",
    "application/trig": "ttl",
    "application/rdf+xml": "xml",
    "application/ld+json": "json",
}


class Server(ThreadingHTTPServer):
    """Answers each address with what `answers` has for it, and keeps the requests."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.answers, self.accepted = {}, []

    def serve(self, path, content_type, body, status=200, location=None):
        self.answers[path] = (status, content_type, body, location)
        return f"http://127.0.0.1:{self.server_port}{path}"


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        status, content_type, body, location = self.server.answers[self.path]
        self.server.accepted.append(self.headers["Accept"])
        self.send_response(status)
        if content_type is not None:
            self.send_header("Content-Type", content_type)
        if location is not None:
            self.send_header("Location", location)
        self.send_header("Content-Length", str(len(body.encode())))
        self.end_headers()
        self.wfile.write(body.encode())

    def log_message(self, *_):
        pass


@pytest.fixture
def server():
    with Server() as result:
        thread = threading.Thread(target=result.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        yield result
        result.shutdown()
        thread.join()


def result(make, url, **options):
    """The objects, or what kind of error it is: the texts of parse errors differ."""
    graph = make()
    try:
        graph.parse(url, **options)
    except PluginException as error:
        return str(error)
    except Exception:
        return "a parse error"
    return sorted(map(str, graph.objects()))


@pytest.mark.parametrize(("content_type", "body"), TYPES.items())
def test_the_content_type_gives_the_format(server, content_type, body):
    url = server.serve("/document", content_type, BODIES[body])
    assert result(ReferenceGraph, url) == result(Graph, url) == result(Dataset, url) == ["é"]


@pytest.mark.parametrize(
    "content_type", [None, "text/plain", "application/octet-stream", "text/html"]
)
def test_another_content_type_leaves_the_extension(server, content_type):
    outcomes = []
    for name, body in product(("d", "d.nt", "d.ttl", "d.rdf", "d.jsonld", "d.ttl?v=1"), BODIES):
        url = server.serve(f"/{name}", content_type, BODIES[body])
        expected = result(ReferenceGraph, url)
        assert result(Graph, url) == expected, (name, body)
        outcomes.append(expected)
    assert ["é"] in outcomes
    if content_type is not None:
        assert any("No plugin registered" in outcome for outcome in outcomes)


@pytest.mark.parametrize("status", [301, 302, 303, 307, 308])
def test_redirects_are_followed(server, status):
    target = server.serve("/target", "text/turtle", BODIES["ttl"])
    url = server.serve("/document.rdf", None, "", status, target)
    assert result(ReferenceGraph, url) == result(Graph, url) == ["é"]


def test_an_error_status_is_an_error(server):
    url = server.serve("/document", None, "", 404)
    with pytest.raises(HTTPError):
        Graph().parse(url)


@pytest.mark.parametrize("name", [None, "turtle", "text/turtle", "xml", "nt", "json-ld", "trix"])
def test_the_server_gets_the_same_accept_header(server, name):
    url = server.serve("/document", "text/turtle", BODIES["ttl"])
    for make in (ReferenceGraph, Graph):
        result(make, url, format=name)
    first, second = server.accepted
    assert first == second
