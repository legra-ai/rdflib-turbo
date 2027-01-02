"""Prepared queries without a native translation give RDFLib's results (ADR 0046)."""

import json
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
from operator import attrgetter
from threading import Barrier

import pytest
from rdflib import BNode, ConjunctiveGraph, Dataset, Literal, URIRef, Variable
from rdflib import Graph as ReferenceGraph
from rdflib.compare import isomorphic
from rdflib.plugins.sparql import CUSTOM_EVALS, prepareQuery
from rdflib.plugins.sparql.operators import register_custom_function, unregister_custom_function
from rdflib_turbo import Graph, StoreDataset
from rdflib_turbo import graph as facade
from rdflib_turbo._prepared import UnsupportedPrepared, snapshot
from rdflib_turbo.graph import RDFLibStore

# With a "#" on its line, RDFLib's parser does not see a SERVICE.
PREFIXES = "PREFIX : <http://e/>\nPREFIX xsd: <http://www.w3.org/2001/XMLSchema#>\n"
A, G1, G2 = (URIRef(f"http://e/{name}") for name in ("a", "g1", "g2"))
# The same terms for both engines: a parser can write a value or name a node in its own way.
STATEMENTS = list(
    ReferenceGraph().parse(
        data="""@prefix : <http://e/> . @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
        :a :p :b ; :v 1, 2 ; :n "Ann" ; :l "chat"@fr ;
           :d "2020-02-03T04:05:06+00:00"^^xsd:dateTime .
        :b :p :c ; :v 3 ; :q :a . :c :n "Bob" ; :v 2.5 ; :w "x" .
        :d :p :a ; :n "" ; :v "7.0"^^xsd:double . _:x :p [ :n "blank" ] .""",
        format="turtle",
    )
)

EXPRESSIONS = """
STR(?v)
LANG(?v)
DATATYPE(?v)
IRI(CONCAT("http://e/", STR(?v)))
ISBLANK(BNODE("x"))
ABS(?v)
CEIL(?v)
FLOOR(?v)
ROUND(?v)
CONCAT(STR(?v), "-")
STRLEN(STR(?v))
UCASE(STR(?v))
LCASE(STR(?v))
ENCODE_FOR_URI(STR(?v))
CONTAINS(STR(?v), "n")
STRSTARTS(STR(?v), "A")
STRENDS(STR(?v), "n")
STRBEFORE(STR(?v), "n")
STRAFTER(STR(?v), "n")
YEAR(?v)
MONTH(?v)
DAY(?v)
HOURS(?v)
MINUTES(?v)
SECONDS(?v)
TIMEZONE(?v)
TZ(?v)
MD5(STR(?v))
SHA1(STR(?v))
SHA256(STR(?v))
SHA384(STR(?v))
SHA512(STR(?v))
COALESCE(?none, ?v)
IF(ISIRI(?v), 1, 0)
STRLANG("a", "en")
STRDT("1", xsd:integer)
SAMETERM(?v, 1)
ISURI(?v)
ISBLANK(?v)
ISLITERAL(?v)
ISNUMERIC(?v)
REGEX(STR(?v), "N", "i")
REPLACE(STR(?v), "n", "m")
SUBSTR(STR(?v), 2)
SUBSTR(STR(?v), 2, 1)
LANGMATCHES(LANG(?v), "*")
?v + 1
?v - 1
?v * 2
?v / 2
1 / 0
!BOUND(?none)
?v IN (1, 3)
?v NOT IN (1, 3)
?v IN (1, 1 / 0)
xsd:string(?v)
xsd:integer(?v)
xsd:decimal(?v)
xsd:double(?v)
xsd:boolean(?v)
xsd:dateTime(?v)
:unknown(?v)
""".strip().splitlines()
AGGREGATES = [
    *(f"SELECT ({name} AS ?r) {{ ?s :v ?v }}" for name in ("COUNT(*)", "SUM(?v)", "AVG(?v)")),
    *(
        f"SELECT ?s ({name} AS ?r) {{ ?s :v ?v }} GROUP BY ?s"
        for name in (
            "COUNT(*)",
            "COUNT(DISTINCT ?v)",
            "SUM(?v)",
            "SUM(DISTINCT ?v)",
            "AVG(?v)",
            "MIN(?v)",
            "MAX(?v)",
            "SAMPLE(?s)",
            "COUNT(?v) + 1",
            "COUNT(?none)",
        )
    ),
    'SELECT ?s (GROUP_CONCAT(?v; separator="|") AS ?r) { ?s :n ?v } GROUP BY ?s',
    "SELECT ?s { ?s :v ?v } GROUP BY ?s HAVING(COUNT(*) > 1)",
    "SELECT ?k (COUNT(*) AS ?n) { ?s ?p ?v } GROUP BY (ISIRI(?v) AS ?k) ORDER BY ?n",
    "SELECT ?s { ?s :absent ?v } GROUP BY ?s",
]
PATHS = [
    f"SELECT * {{ {start} {path} {end} }}"
    for path in (
        ":p/:p",
        ":p|:q",
        ":p+",
        ":p*",
        ":p?",
        "^:p",
        "^:p/:p",
        "!:p",
        "!(:p|:q)",
        "(:p|:q)+",
        "(:p/:p)*",
        ":p+/:n",
    )
    for start, end in (("?s", "?o"), (":a", "?o"), ("?s", ":a"), (":a", ":c"), (":absent", "?o"))
]
PATTERNS = [
    "SELECT ?s { ?s :n ?n } ORDER BY STRLEN(?n) ?s LIMIT 2",
    "SELECT DISTINCT ?s { ?s :v ?v FILTER(?v + 0 > 0) }",
    "SELECT * { ?s :v ?v MINUS { ?s :n ?n FILTER(STRLEN(?n) = 3) } }",
    "SELECT * { ?s :v ?v FILTER EXISTS { ?s :p/:p ?o } }",
    "SELECT * { ?s :v ?v FILTER NOT EXISTS { ?s :n ?n FILTER(STRLEN(?n) = 3) } }",
    "SELECT * { ?s :v ?v OPTIONAL { ?s :n ?n FILTER(STRLEN(?n) = ?v + 1) } }",
    "SELECT * { { ?s :p+ :c } UNION { ?s :n ?n } }",
    "SELECT * { ?s :v ?v FILTER(BOUND(?v)) }",
    "SELECT * { ?s :v ?v FILTER EXISTS { ?s :n ?n FILTER(STR(?n) != '') } }",
    "SELECT * { ?s :v ?v FILTER EXISTS { SELECT ?s { ?s :p ?o } GROUP BY ?s } }",
    "SELECT * { ?s :p ?o { SELECT ?s (MAX(?v) AS ?m) { ?s :v ?v } GROUP BY ?s } }",
    "SELECT * { ?s :v ?v } ORDER BY STR(?v)",
    "SELECT * { ?s :n ?n FILTER(IF(?n > 'A', true, false)) }",
    "SELECT * { VALUES (?s ?x) { (:a 1) (:b UNDEF) } ?s :p* ?o }",
    "SELECT * { ?s :v ?v BIND(?v * 2 AS ?w) FILTER(?w > 2) }",
]
OTHER_FORMS = [
    "ASK { :a :p/:p :c }",
    "ASK { :a :p/:p :z }",
    "CONSTRUCT { ?s :c ?r } { ?s :v ?v BIND(?v + 1 AS ?r) }",
    "CONSTRUCT { [] :c ?s } { ?s :p+ :c }",
    "CONSTRUCT WHERE { ?s :p ?o }",
    "DESCRIBE ?s { ?s :p/:p :c }",
    "DESCRIBE :b ?s { ?s :n ?n FILTER(STRLEN(?n) = 3) }",
]
QUERIES = [
    *(f"SELECT ?s ?p ({text} AS ?r) {{ ?s ?p ?v }}" for text in EXPRESSIONS),
    *(f"SELECT * {{ ?s ?p ?v FILTER({text}) }}" for text in EXPRESSIONS),
    *AGGREGATES,
    *PATHS,
    *PATTERNS,
    *OTHER_FORMS,
]
DATASET_QUERIES = [
    "SELECT * { GRAPH ?g { ?s :p/:p ?o } }",
    "SELECT * { GRAPH :g1 { ?s :v ?v FILTER(?v + 0 > 1) } }",
    "SELECT * { ?s :p/:p ?o }",
    'SELECT * { GRAPH ?g { ?s :v ?v } FILTER(STR(?g) = "http://e/g1") }',
    "SELECT * FROM :g1 { ?s :p/:p ?o }",
    "SELECT * FROM NAMED :g1 { GRAPH ?g { ?s :p+ ?o } }",
    "SELECT * FROM :g1 FROM NAMED :g2 { ?s :v ?v GRAPH ?g { ?s :n ?n FILTER(STRLEN(?n) = 3) } }",
    "SELECT ?g (COUNT(*) AS ?n) { GRAPH ?g { ?s ?p ?v } } GROUP BY ?g",
    "ASK { GRAPH :g2 { ?s :n ?n FILTER(STRLEN(?n) = 3) } }",
    "CONSTRUCT { ?s :in ?g } { GRAPH ?g { ?s :p/:p ?o } }",
    "DESCRIBE ?s { ?s :p/:p ?o }",
]


def prepared(source):
    return prepareQuery(PREFIXES + source)


def filled(target):
    for subject, predicate, term in STATEMENTS:
        if isinstance(term, Literal):
            # A Literal keeps its Python value. Other tests use owlrl, which changes how
            # RDFLib makes these values for as long as the process runs.
            term = Literal(str(term), term.language, term.datatype, normalize=False)
        target.add((subject, predicate, term))
    return target


def filled_dataset(target):
    default = target.default_graph if isinstance(target, Dataset) else target.default_context
    default.add((URIRef("http://e/b"), URIRef("http://e/p"), URIRef("http://e/c")))
    default.add((URIRef("http://e/z"), URIRef("http://e/p"), URIRef("http://e/b")))
    filled(target.get_context(G1))
    target.get_context(G2).add((A, URIRef("http://e/n"), Literal("Eve")))
    return target


def rows(result):
    return Counter(
        frozenset((name, term) for name, term in row.items() if term is not None)
        for row in result.bindings
    )


def equal(actual, expected):
    assert actual.type == expected.type
    if actual.type == "SELECT":
        assert actual.vars == expected.vars
        assert rows(actual) == rows(expected)
        assert len(actual) == len(expected)
        assert Counter(actual) == Counter(expected)
        assert Counter(actual) == Counter(expected)  # A second time.
    elif actual.type == "ASK":
        assert (bool(actual), len(actual)) == (bool(expected), len(expected))
    else:
        assert isomorphic(actual.graph, expected.graph)


def test_none_of_these_queries_has_a_native_translation():
    for source in (*QUERIES, *DATASET_QUERIES):
        try:
            snapshot(prepared(source), dataset_context=True)
        except UnsupportedPrepared:
            continue
        # The others are here for the forms and the graphs that they read.
        assert source.startswith("SELECT * FROM") or "GRAPH" in source, source


@pytest.mark.parametrize("source", QUERIES)
def test_a_graph_gives_the_results_of_rdflib(source):
    reference, graph = filled(ReferenceGraph()), filled(Graph())
    for bindings in ({}, {"s": A}, {"?v": Literal(1)}, {"none": Literal("x")}):
        equal(
            graph.query(prepared(source), initBindings=bindings),
            reference.query(prepared(source), initBindings=bindings),
        )


@pytest.mark.parametrize("source", [*DATASET_QUERIES, *QUERIES[::7]])
@pytest.mark.parametrize("union", [False, True])
def test_a_dataset_gives_the_results_of_rdflib(source, union):
    reference = filled_dataset(Dataset(default_union=union))
    dataset = filled_dataset(StoreDataset(default_union=union))
    for bindings in ({}, {"s": A}):
        equal(
            dataset.query(prepared(source), initBindings=bindings),
            reference.query(prepared(source), initBindings=bindings),
        )


@pytest.mark.parametrize("source", QUERIES[::5])
@pytest.mark.parametrize("name", [G1, G2])
def test_a_named_graph_gives_the_results_of_rdflib(source, name):
    reference, dataset = filled_dataset(Dataset()), filled_dataset(StoreDataset())
    equal(
        dataset.graph(name).query(prepared(source)), reference.graph(name).query(prepared(source))
    )


@pytest.mark.parametrize("source", [*DATASET_QUERIES, *QUERIES[::7]])
@pytest.mark.parametrize("kind", [ConjunctiveGraph, Dataset])
def test_graph_classes_of_rdflib_on_our_store_give_its_results(source, kind):
    equal(
        filled_dataset(kind(store=RDFLibStore())).query(prepared(source)),
        filled_dataset(kind()).query(prepared(source)),
    )


def test_a_result_behaves_as_in_rdflib():
    source = "SELECT ?s ?r { ?s :n ?n BIND(STRLEN(?n) AS ?r) } ORDER BY ?s"
    expected = filled(ReferenceGraph()).query(prepared(source))
    actual = filled(Graph()).query(prepared(source))
    assert [row.s for row in actual if isinstance(row.s, URIRef)] == [
        row.s for row in expected if isinstance(row.s, URIRef)
    ]
    for name in ("json", "xml", "csv", "txt"):
        named = "SELECT ?s ?r { ?s :v ?v BIND(STR(?v) AS ?r) } ORDER BY ?s ?r"
        assert filled(Graph()).query(prepared(named)).serialize(format=name) == filled(
            ReferenceGraph()
        ).query(prepared(named)).serialize(format=name)


def test_graph_on_a_single_graph_needs_a_dataset_only_in_rdflib():
    native, other = (
        prepared(f"SELECT * {{ GRAPH ?g {{ ?s {path} ?o }} }}") for path in (":p", ":p/:p")
    )
    assert len(filled(Graph()).query(native)) == 0
    for graph, query in ((ReferenceGraph(), native), (ReferenceGraph(), other), (Graph(), other)):
        with pytest.raises(Exception, match="requiring a dataset"):
            list(filled(graph).query(query))


def test_the_algebra_counts_and_not_the_text():
    query = prepared("SELECT ?o { :a :p/:p ?o }")
    query.algebra.p.p = prepared("SELECT ?o { :a :p/:p/:q ?o }").algebra.p.p
    before = repr(query.algebra)
    equal(filled(Graph()).query(query), filled(ReferenceGraph()).query(query))
    query._original_args = ("not a query", {}, None)
    assert [row.o for row in filled(Graph()).query(query)] == []
    assert repr(query.algebra) == before


@pytest.mark.parametrize(
    "source",
    [
        "SELECT ?v ?t { ?s :v ?v BIND(STR(?v) AS ?t) FILTER(STRLEN(STR(?v)) > 0) }",
        "SELECT ?v (:raw(?v) AS ?t) { ?s :v ?v }",
        "SELECT ?v (MAX(STR(?v)) AS ?t) { ?s :v ?v } GROUP BY ?v",
    ],
)
def test_threads_can_share_a_prepared_query(source):
    """RDFLib keeps the current row in the query, so its own threads mix up their rows."""
    raw, graph, query = URIRef("http://e/raw"), Graph(), prepared(source)
    register_custom_function(raw, lambda part, row: Literal(str(part.expr[0])), raw=True)
    for number in range(100):
        graph.add((URIRef(f"http://e/s{number}"), URIRef("http://e/v"), Literal(number)))
    # Threads that are the first to use a graph can collide while each makes this manager.
    assert graph.namespace_manager
    expected = {(Literal(number), Literal(str(number))) for number in range(100)}
    workers, interval = 6, sys.getswitchinterval()
    start = Barrier(workers)

    def work(_):
        start.wait()
        return [set(graph.query(query)) == expected for _ in range(10)]

    sys.setswitchinterval(1e-6)
    try:
        with ThreadPoolExecutor(workers) as pool:
            assert all(all(answers) for answers in pool.map(work, range(workers)))
    finally:
        sys.setswitchinterval(interval)
        unregister_custom_function(raw)


def test_an_evaluation_ignores_the_row_of_another_one():
    query = prepared("SELECT (STR(?v) AS ?t) { :b :v ?v }")
    part = query.algebra.p.p.expr
    assert part.name == "Builtin_STR"
    part.ctx = {Variable("v"): Literal("other")}
    assert [str(row.t) for row in filled(Graph()).query(query)] == ["3"]
    assert part.ctx == {Variable("v"): Literal("other")}


def test_a_changed_expression_counts():
    query, graph = prepared("SELECT (STR(?v) AS ?t) { :b :v ?v }"), filled(Graph())
    part = query.algebra.p.p.expr
    assert [str(row.t) for row in graph.query(query)] == ["3"]
    part.arg = Literal("attribute")  # It hides the item with this name.
    assert [str(row.t) for row in graph.query(query)] == ["attribute"]
    part._evalfn = lambda row: Literal("function")
    assert [str(row.t) for row in graph.query(query)] == ["function"]


def test_a_raw_function_gets_its_expression_and_the_row():
    name, seen = URIRef("http://e/raw"), []

    def function(part, row):
        seen.append((type(part).__name__, part.name, part.iri, list(part.expr), row["s"]))
        return Literal(1)

    register_custom_function(name, function, raw=True)
    try:
        query = prepared("SELECT (:raw(?v, 5) AS ?r) { ?s :v ?v FILTER(?s = :b) }")
        assert len(filled(Graph()).query(query)) == 1
    finally:
        unregister_custom_function(name, function)
    values = [Literal(3), Literal(5)]
    assert seen == [("Expr", "Function", name, values, URIRef("http://e/b"))]


def test_names_come_from_the_prepared_query():
    query = prepareQuery("SELECT ?o { ?s e:p/e:p ?o }", initNs={"e": "http://e/"})
    graph = filled(Graph())
    expected = Counter(filled(ReferenceGraph()).query(query))
    assert Counter(graph.query(query, initNs={"e": "http://other/"})) == expected


@pytest.fixture
def calls():
    """A registered function that remembers its calls."""
    seen = []

    def function(value):
        seen.append(value)
        if value == Literal(3):
            raise KeyboardInterrupt
        return Literal(f"<{value}>")

    register_custom_function(URIRef("http://e/f"), function)
    yield seen
    unregister_custom_function(URIRef("http://e/f"), function)


@pytest.mark.parametrize(
    "source",
    [
        "SELECT (:f(?n) AS ?r) { ?s :n ?n }",
        "SELECT ?n { ?s :n ?n FILTER(:f(?n) = '<Ann>') }",
        "ASK { ?s :n ?n FILTER(:f(?n) = 'never') }",
        "CONSTRUCT { ?s :r ?r } { ?s :n ?n BIND(:f(?n) AS ?r) }",
    ],
)
@pytest.mark.parametrize("factory", [Graph, StoreDataset])
def test_a_registered_function_is_called_once_for_each_row(source, factory, calls):
    target = factory()
    filled(target if factory is Graph else target.default_graph)
    result = target.query(prepared(source))
    len(result), list(result), list(result)
    assert Counter(calls) == Counter(o for _, p, o in STATEMENTS if p == URIRef("http://e/n"))


def test_an_interruption_does_not_start_the_query_again(calls):
    graph, query = filled(Graph()), prepared("SELECT (:f(?v) AS ?r) { ?s :v ?v } ORDER BY ?v")
    with pytest.raises(KeyboardInterrupt):
        list(graph.query(query))  # With ORDER BY, the evaluation is in `query`.
    assert calls.count(Literal(3)) == 1
    assert len(calls) == len(set(calls))


def test_the_choice_comes_before_a_custom_evaluation(monkeypatch):
    seen = []

    def evaluation(context, part):
        seen.append(part.name)
        raise NotImplementedError

    monkeypatch.setitem(CUSTOM_EVALS, "test", evaluation)
    query = prepared("SELECT ?o { :a :p/:p ?o }")
    with pytest.raises(UnsupportedPrepared):
        snapshot(query)
    assert seen == []
    assert len(filled(Graph()).query(query)) == 1
    assert seen == ["SelectQuery", "Project", "BGP"]


@pytest.mark.parametrize("error", [NotImplementedError, TypeError, KeyError, KeyboardInterrupt])
def test_an_error_of_the_native_engine_is_final(error, monkeypatch):
    """Only a refused translation leads to RDFLib, whatever the type of a later error."""

    class Native:
        def query_prepared(self, *arguments):
            raise error("while evaluating")

    graph = filled(Graph())
    monkeypatch.setattr(type(graph.store.backend), "_native", Native(), raising=False)
    graph.store.backend.__dict__.pop("_native", None)
    monkeypatch.setattr(
        facade.RDFLibStore, "_query_in_rdflib", lambda *arguments: pytest.fail("second evaluation")
    )
    with pytest.raises(error, match="while evaluating"):
        graph.query(prepared("SELECT * { ?s :p ?o }"))


@pytest.mark.parametrize("source", ["SELECT * { ?s :p ?o }", "SELECT * { ?s :p/:p ?o }"])
def test_a_wrong_binding_is_an_error_on_both_routes(source):
    with pytest.raises(TypeError, match="Unsupported RDF term"):
        filled(Graph()).query(prepared(source), initBindings={"s": "text"})


def test_an_error_in_the_data_only_leaves_out_its_row():
    source = "SELECT ?s ?r { ?s :v ?v BIND(1 / (?v - 1) AS ?r) }"
    equal(filled(Graph()).query(prepared(source)), filled(ReferenceGraph()).query(prepared(source)))


@pytest.fixture
def no_addresses(monkeypatch):
    def refuse(*arguments, **options):
        raise AssertionError(f"An address was opened: {arguments}")

    monkeypatch.setattr("socket.socket.connect", refuse)
    monkeypatch.setattr("rdflib.plugins.sparql.evaluate.urlopen", refuse)
    monkeypatch.setattr("rdflib.parser._urlopen", refuse)
    monkeypatch.setattr("rdflib.plugins.sparql.sparql.QueryContext.load", refuse)


@pytest.mark.parametrize(
    "body",
    [
        "SERVICE <http://localhost:9/> { ?s :p ?o } FILTER(STR(?s) = 'x')",
        "?s :p/:p ?o SERVICE SILENT <http://localhost:9/> { ?s :q ?o }",
        "?s :p ?o FILTER(?s IN (:a)) OPTIONAL { SERVICE <http://localhost:9/> { ?s :q ?o } }",
        "?s :p/:p ?o FILTER EXISTS { SERVICE <http://localhost:9/> { ?s :q ?o } }",
    ],
)
@pytest.mark.parametrize(
    "factory",
    [
        Graph,
        StoreDataset,
        # These would evaluate the query themselves after a NotImplementedError.
        lambda: ReferenceGraph(store=RDFLibStore()),
        lambda: Dataset(store=RDFLibStore()),
        lambda: ConjunctiveGraph(store=RDFLibStore()),
    ],
)
@pytest.mark.parametrize("clause", ["", "FROM :g1"])
def test_a_service_is_asked_as_for_the_text(body, factory, clause, no_addresses, monkeypatch):
    asked = []

    class Answer(BytesIO):
        status, headers = 200, {}

    def answer(request):
        asked.append(request.full_url)
        row = {name: {"type": "uri", "value": str(A)} for name in ("s", "o")}
        found = {"head": {"vars": ["s", "o"]}, "results": {"bindings": [row]}}
        return Answer(json.dumps(found).encode())

    monkeypatch.setattr("rdflib_turbo._service.urlopen", answer)
    target = factory()
    getattr(target, "default_context", target).add((A, URIRef("http://e/p"), A))
    source = f"SELECT * {clause} {{ {body} }}"
    from_text = list(target.query(PREFIXES + source))
    requests = len(asked)
    assert list(target.query(prepared(source))) == from_text
    assert len(asked) == 2 * requests
    assert clause or requests
    assert all(url.startswith("http://localhost:9/?query=") for url in asked)


@pytest.mark.parametrize(
    "factory", [Graph, lambda: ReferenceGraph(store=RDFLibStore())], ids=["ours", "RDFLib's"]
)
@pytest.mark.parametrize("prepare", [str, prepareQuery])
def test_a_variable_address_is_never_left_to_rdflib(factory, prepare, no_addresses):
    with pytest.raises(RuntimeError, match="variable"):
        list(factory().query(prepare("SELECT * { SERVICE ?endpoint { ?s ?p ?o } }")))


def test_a_service_that_replaces_a_part_is_found(no_addresses):
    query = prepared("SELECT * { ?s :p/:p ?o }")
    query.algebra.p.p = prepared("SELECT * { ?s :p/:p ?o SERVICE <http://localhost:9/> {} }")
    query.algebra.p.p = query.algebra.p.p.algebra.p.p
    with pytest.raises(RuntimeError, match="SERVICE is not supported"):
        Graph().query(query)


@pytest.mark.parametrize("clause", ["FROM", "FROM NAMED"])
@pytest.mark.parametrize("body", ["{ ?s :p/:p ?o }", "{ GRAPH ?g { ?s :p/:p ?o } }"])
@pytest.mark.parametrize(
    "factory",
    [
        StoreDataset,
        lambda: Dataset(store=RDFLibStore()),
        lambda: ConjunctiveGraph(store=RDFLibStore()),
    ],
)
def test_from_opens_no_address(clause, body, factory, no_addresses):
    dataset = filled_dataset(factory())
    for address in ("<http://localhost:9/data>", "<file:///etc/hosts>"):
        assert len(dataset.query(prepared(f"SELECT * {clause} {address} {body}"))) == 0


def test_a_transaction_goes_on_after_such_a_query():
    dataset = StoreDataset()
    with dataset.transaction() as transaction:
        filled(transaction.default_graph)
        query = prepared("SELECT ?o { :a :p/:p ?o }")
        assert len(transaction.query(query)) == 1
        assert len(transaction.default_graph.query(query)) == 1
        transaction.default_graph.add((A, URIRef("http://e/p"), URIRef("http://e/d")))
    assert (A, URIRef("http://e/p"), URIRef("http://e/d")) in dataset.default_graph


def test_a_single_graph_of_rdflib_on_our_store_ignores_from(no_addresses):
    query = prepared("SELECT * FROM <http://localhost:9/data> { ?s :p/:p ?o }")
    store = RDFLibStore()
    filled(ReferenceGraph(store=store, identifier=G1))
    actual = ReferenceGraph(store=store, identifier=G1).query(query)
    equal(actual, filled(ReferenceGraph()).query(query))


def test_reading_after_the_transaction_is_an_error():
    dataset = StoreDataset()
    with dataset.transaction() as transaction:
        filled(transaction.default_graph)
        result = transaction.query(prepared("SELECT ?o { :a :p/:p ?o }"))
    with pytest.raises(RuntimeError):
        list(result)


def test_a_query_changes_nothing():
    graph = filled(Graph())
    before, prefixes = set(graph), dict(graph.namespaces())
    for source in OTHER_FORMS:
        graph.query(prepared(source))
    assert set(graph) == before
    assert dict(graph.namespaces()) == prefixes


def test_the_result_has_the_profile_of_the_graph():
    graph = filled(Graph())
    native = graph.query(prepared("SELECT * { ?s :p ?o }"))
    result = graph.query(prepared("CONSTRUCT WHERE { ?s :p ?o }"))
    assert type(result.graph) is Graph
    fields = attrgetter("requested", "canonical", "policy_id")
    for conformance in (result.conformance, result.graph.store.backend.conformance):
        assert fields(conformance) == fields(native.conformance)


def test_translated_queries_stay_native(monkeypatch):
    monkeypatch.setattr(
        facade.RDFLibStore, "_query_in_rdflib", lambda *arguments: pytest.fail("not native")
    )
    graph = filled(Graph())
    assert len(graph.query(prepared("SELECT * { ?s :p ?o FILTER(?s = :a) }"))) == 1


def test_an_unknown_part_is_an_error_of_rdflib():
    from rdflib.plugins.sparql.parserutils import CompValue

    query = prepared("SELECT * { ?s :p ?o }")
    query.algebra.p.p = CompValue("Unknown", _vars={Variable("s")})
    with pytest.raises(Exception, match="I dont know: Unknown"):
        list(Graph().query(query))


def test_the_same_blank_node_can_be_bound():
    node = BNode()
    graph = Graph()
    graph.add((node, URIRef("http://e/n"), Literal("Ann")))
    query = prepared("SELECT ?n { ?s :n ?n FILTER(STRLEN(?n) = 3) }")
    assert len(graph.query(query, initBindings={"s": node})) == 1
    assert len(graph.query(query, initBindings={"s": BNode()})) == 0
