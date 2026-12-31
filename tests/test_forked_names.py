"""What is random or new in a forked child is so in no other process."""

import json
import multiprocessing
import os
import subprocess
import sys
import textwrap

import pytest
import rdflib
from rdflib_turbo import BNode, Dataset, Graph, Store
from rdflib_turbo._native import SharedShapes, shacl

pytestmark = pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")

SHAPES = """
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:S> a sh:NodeShape ; sh:targetNode <urn:x> ;
    sh:property [ sh:path <urn:q> ; sh:minCount 1 ] ;
    sh:rule [ a sh:SPARQLRule ; sh:construct "CONSTRUCT { [] <urn:made> $this } WHERE {}" ] .
"""
DIFFERENT = """
@prefix owl: <http://www.w3.org/2002/07/owl#> .
<urn:x> owl:sameAs <urn:y> ; owl:differentFrom <urn:y> .
"""
DOCUMENTS = {
    "nt": "_:a <urn:p> _:b .",
    "nquads": "_:a <urn:p> _:b <urn:g> .",
    "turtle": "_:a <urn:p> [ <urn:q> 1 ], (1 2) .",
    "trig": "<urn:g> { _:a <urn:p> [] }",
    "n3": "_:a <urn:p> [] . { ?x ?y ?z } => { [] <urn:v> _:a } .",
    # A name in the document stays, as in RDFLib.
    "json-ld": '{"urn:p": {"urn:q": 1}}',
    "xml": """
        <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:u="urn:">
          <rdf:Description rdf:nodeID="a"><u:p rdf:parseType="Resource"/></rdf:Description>
        </rdf:RDF>""",
}


def blank(quads):
    return sorted({str(term) for quad in quads for term in quad if isinstance(term, rdflib.BNode)})


def document(make, name):
    # A document with formulas can only be read into a graph.
    return blank(make().parse(data=DOCUMENTS[name], format=name))


def in_a_store(name):
    with Store() as store:
        store.parse(data=DOCUMENTS[name], format=name)
        return blank(Dataset(store=store).quads())


def in_a_transaction():
    with Store() as store:
        with store.transaction() as transaction:
            transaction.parse(data=DOCUMENTS["turtle"])
            transaction.update("INSERT { [] <urn:p> [] } WHERE {}")
        return blank(Dataset(store=store).quads())


def query(text):
    return [str(term) for row in Graph().query(text) for term in row if str(term) != "urn:p"]


def update(text):
    graph = Graph()
    graph.update(text)
    return blank(graph)


def errors():
    with Store() as store:
        store.parse(data=DIFFERENT)
        store.infer(inference="owlrl")
        return blank(Dataset(store=store).quads())


def report():
    "The nodes of the shapes, of the report and of what a rule makes."
    policies = {
        "_policy": shacl._REGEX_POLICY,
        "_comparison_policy": shacl._VALUE_COMPARISON_POLICY,
    }
    graph = Graph()
    shapes = SharedShapes(SHAPES, True, [], **policies)
    with graph._validate_shared_shapes(shapes, "{}", True) as result:
        terms = result[1][0]
        return [name for kind, name, *_ in terms if kind == 1] + blank(graph)


NEW = {
    **{
        f"graph-{name}": lambda name=name: document(Graph, name)
        for name in ("nt", "turtle", "n3", "json-ld", "xml")
    },
    **{f"dataset-{name}": lambda name=name: document(Dataset, name) for name in DOCUMENTS},
    **{
        f"store-{name}": lambda name=name: in_a_store(name)
        for name in ("nt", "nquads", "turtle", "trig", "json-ld", "xml")
    },
    "transaction": in_a_transaction,
    "UUID": lambda: query("SELECT (UUID() AS ?new) {}"),
    "STRUUID": lambda: query("SELECT (STRUUID() AS ?new) {}"),
    "RAND": lambda: query("SELECT (RAND() AS ?new) {}"),
    "BNODE": lambda: query("SELECT (BNODE() AS ?new) {}"),
    "BNODE-with-a-name": lambda: query('SELECT (BNODE("x") AS ?new) {}'),
    "CONSTRUCT": lambda: query("CONSTRUCT { [] <urn:p> [] } {}"),
    "INSERT-DATA": lambda: update("INSERT DATA { [] <urn:p> _:a }"),
    "INSERT-WHERE": lambda: update("INSERT { [] <urn:p> _:a } WHERE {}"),
    "BNode": lambda: [str(BNode())],
    "inference": errors,
    "SHACL": report,
}

# Each process uses everything once before it forks, as a server does.
PROGRAM = """
import json, os, signal, sys, threading
sys.path.insert(0, sys.argv[1])
import test_forked_names as names

def all_new():
    found = {}
    for name, new in names.NEW.items():
        found[name] = new()
    return found

def child(generations):
    "What each new process finds: a child, or it and its own child."
    read, write = os.pipe()
    process = os.fork()
    if not process:
        signal.alarm(60)
        found = [all_new()]
        if generations > 1:
            found += child(generations - 1)
        with open(write, "w") as pipe:
            json.dump(found, pipe)
        os._exit(0)
    os.close(write)
    with open(read) as pipe:
        found = json.load(pipe)
    assert os.waitpid(process, 0)[1] == 0
    return found

def in_a_thread(action):
    found = []
    thread = threading.Thread(target=lambda: found.extend(action()))
    thread.start()
    thread.join()
    return found

all_new()
found = child(2) + child(2) + in_a_thread(lambda: [all_new(), *child(1), *child(1)])
json.dump([*found, all_new()], sys.stdout)
"""


@pytest.fixture(scope="module")
def processes():
    ran = subprocess.run(
        [
            *(sys.executable, "-W", "ignore", "-c", textwrap.dedent(PROGRAM)),
            os.path.dirname(__file__),
        ],
        capture_output=True,
        text=True,
        timeout=150,
    )
    assert ran.returncode == 0, ran.stderr
    return json.loads(ran.stdout)


@pytest.mark.parametrize("name", NEW)
def test_no_two_processes_make_the_same(processes, name):
    # Four children and grandchildren, a thread with two children, and the parent.
    assert len(processes) == 8
    assert all(process[name] for process in processes)
    found = [new for process in processes for new in process[name]]
    assert len(set(found)) == len(found)


def one_uuid(_):
    return query("SELECT (UUID() AS ?new) {}")[0]


@pytest.mark.filterwarnings("ignore::DeprecationWarning")
def test_workers_of_multiprocessing_make_their_own():
    one_uuid(None)
    context = multiprocessing.get_context("fork")
    found = []
    for _ in range(4):
        with context.Pool(1) as pool:
            found += pool.map(one_uuid, range(3))
    assert len(set(found)) == 12
