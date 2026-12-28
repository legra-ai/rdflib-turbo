"""RDFLib initial query bindings remain native and preserve projection scopes."""

import pytest
from rdflib import BNode, Literal, Namespace, Variable
from rdflib import Graph as ReferenceGraph
from rdflib.namespace import XSD
from rdflib_turbo import Graph, Store, StoreDataset

EX = Namespace("urn:bindings:")
QUERIES = [
    "SELECT ?label WHERE { ?s <urn:bindings:label> ?label }",
    "SELECT ?label WHERE { { SELECT ?label WHERE { ?s <urn:bindings:label> ?label } } }",
    "SELECT (?s AS ?alias) WHERE {}",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:b> } }",
    "SELECT ?s WHERE { BIND (<urn:bindings:b> AS ?s) }",
    "SELECT ?s WHERE { { SELECT ?s WHERE { BIND (<urn:bindings:b> AS ?s) } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } { SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } }",
    "SELECT ?s WHERE { BIND(<urn:bindings:a> AS ?s) { SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } { SELECT ?s WHERE { VALUES ?s { <urn:bindings:b> } } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } OPTIONAL { { SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } { SELECT DISTINCT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } { SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } LIMIT 1 } }",
    "SELECT ?label WHERE { VALUES ?s { <urn:bindings:a> } OPTIONAL { { SELECT ?label WHERE { ?s <urn:bindings:label> ?label } } } }",
    "ASK { ?s <urn:bindings:label> ?label }",
    "CONSTRUCT { ?s <urn:bindings:copy> ?label } WHERE { ?s <urn:bindings:label> ?label }",
    "DESCRIBE ?s WHERE { ?s <urn:bindings:label> ?label }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } FILTER EXISTS { BIND(<urn:bindings:b> AS ?s) } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } FILTER EXISTS { { BIND(<urn:bindings:b> AS ?s) } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } FILTER EXISTS { { SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } } }",
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } FILTER EXISTS { { SELECT DISTINCT ?s WHERE { BIND(<urn:bindings:b> AS ?s) } } } }",
    'SELECT ?s WHERE { BIND(<urn:bindings:b> AS ?s) FILTER EXISTS { ?s <urn:bindings:label> "A" } }',
    "SELECT ?s WHERE { VALUES ?s { <urn:bindings:a> } MINUS { { SELECT ?x WHERE { BIND(1 AS ?x) } } } }",
    "SELECT ?s ?ok WHERE { VALUES ?s { <urn:bindings:a> } { BIND(<urn:bindings:b> AS ?s) BIND(EXISTS { { BIND(<urn:bindings:b> AS ?s) } } AS ?ok) } }",
    "SELECT ?s ?label WHERE { BIND(<urn:bindings:b> AS ?s) { SELECT DISTINCT ?label WHERE { ?s <urn:bindings:label> ?label } } }",
    "SELECT ?o WHERE { VALUES ?s {<urn:bindings:a>} {SELECT ?o WHERE {VALUES ?o {1 1}} LIMIT 2}}",
    "SELECT ?s ?label WHERE { {SELECT DISTINCT ?label WHERE {?s <urn:bindings:label> ?label}} {SELECT DISTINCT ?s WHERE {BIND(<urn:bindings:b> AS ?s)}} }",
]


# RDFLib shows a group the variables of the outer one, merges conflicting rows and drops
# duplicates. These are the answers of SPARQL 1.1 (18.2.1, 18.4) when ?s has no given value.
A, B = Literal("A"), Literal("B")
STANDARD = {
    QUERIES[6]: [],
    QUERIES[7]: [],
    QUERIES[12]: [(A,), (B,)],
    QUERIES[22]: [],
    QUERIES[24]: [(Literal(1),), (Literal(1),)],
}
GROUPED_EXISTS = QUERIES[17]


def expected_value(query, bindings):
    if query == QUERIES[24] or (
        query in STANDARD and "s" not in {str(k).lstrip("?") for k in bindings}
    ):
        return ReferenceGraph().query(query).vars, STANDARD[query]
    if query == GROUPED_EXISTS and not bindings:
        return [Variable("s")], [(EX.a,)]  # The group makes no difference to EXISTS.
    return result_value(fixture(ReferenceGraph()).query(query, initBindings=bindings))


def fixture(graph):
    graph.add((EX.a, EX.label, Literal("A")))
    graph.add((EX.b, EX.label, Literal("B")))
    return graph


def result_value(result):
    if result.type == "ASK":
        return bool(result)
    if result.type == "SELECT":
        return result.vars, sorted(tuple(row) for row in result)
    return set(result.graph)


@pytest.mark.parametrize("query", QUERIES)
@pytest.mark.parametrize("key", ["s", "?s", Variable("s"), None])
def test_initial_bindings_match_reference_without_exposing_hidden_variables(query, key):
    bindings = {} if key is None else {key: EX.a}
    actual = fixture(Graph()).query(query, initBindings=bindings)
    assert result_value(actual) == expected_value(query, bindings)


@pytest.mark.parametrize("query", QUERIES)
def test_unused_bindings_preserve_correlated_algebra_semantics(query):
    bindings = {"unused": EX.a}
    actual = fixture(Graph()).query(query, initBindings=bindings)
    assert result_value(actual) == expected_value(query, bindings)


def test_unused_initial_binding_does_not_restrict_or_extend_projection():
    query = QUERIES[0]
    expected = fixture(ReferenceGraph()).query(query, initBindings={"unused": EX.a})
    actual = fixture(Graph()).query(query, initBindings={"unused": EX.a})
    assert result_value(actual) == result_value(expected)


def test_bindings_read_pending_scoped_transaction_without_other_graphs():
    with Store() as store:
        fixture(Graph(store=store, identifier=EX.outside))
        with store.transaction() as transaction:
            graph = Graph(store=transaction, identifier=EX.input)
            graph.add((EX.a, EX.label, Literal("pending")))
            assert list(graph.query(QUERIES[0], initBindings={"s": EX.a})) == [
                (Literal("pending"),)
            ]


@pytest.mark.parametrize("union", [False, True])
def test_dataset_binding_respects_default_union(union):
    dataset = StoreDataset(default_union=union)
    fixture(dataset.graph(EX.input))
    values = list(dataset.query(QUERIES[0], initBindings={"s": EX.a}))
    assert values == ([(Literal("A"),)] if union else [])


@pytest.mark.parametrize("bindings", [{}, {"unused": EX.a}])
def test_global_unused_binding_participates_in_minus_domain(bindings):
    query = "SELECT ?x WHERE { VALUES ?x {1} MINUS { VALUES ?y {2} } }"
    expected = ReferenceGraph().query(query, initBindings=bindings)
    actual = Graph().query(query, initBindings=bindings)
    assert result_value(actual) == result_value(expected)


@pytest.mark.parametrize(
    "term",
    [
        EX.a,
        BNode("binding"),
        Literal('" } UNION { ?s ?p ?o } #'),
        Literal("01", datatype=XSD.integer, normalize=False),
        Literal("hi", lang="en"),
    ],
)
def test_initial_binding_preserves_exact_term_without_source_interpolation(term):
    query = "SELECT (?input AS ?output) WHERE {}"
    actual = Graph().query(query, initBindings={"input": term})
    assert list(actual) == [(term,)]


@pytest.mark.parametrize("transactional", [False, True])
def test_invalid_python_binding_fails_before_query_and_aborts_transaction(transactional):
    with Store() as store:
        if transactional:
            with pytest.raises(RuntimeError, match="closed"):
                with store.transaction() as transaction:
                    graph = Graph(store=transaction)
                    graph.add((EX.a, EX.label, Literal("pending")))
                    with pytest.raises(TypeError, match="Unsupported RDF term"):
                        graph.query("ASK {}", initBindings={"input": object()})
                    graph.query("ASK {}")
            assert len(Graph(store=store)) == 0
        else:
            with pytest.raises(TypeError, match="Unsupported RDF term"):
                Graph(store=store).query("ASK {}", initBindings={"input": object()})


def test_invalid_native_binding_aborts_even_if_caught():
    with Store() as store:
        with pytest.raises(RuntimeError, match="closed"):
            with store.transaction() as transaction:
                graph = Graph(store=transaction)
                graph.add((EX.a, EX.label, Literal("pending")))
                with pytest.raises(ValueError):
                    transaction._native.query(
                        "ASK {}", False, '{"s":{"type":"invalid","value":"x"}}'
                    )
                transaction._native.query("ASK {}")
        assert len(Graph(store=store)) == 0


def test_initial_bindings_do_not_invoke_python_query_evaluator(monkeypatch):
    import rdflib.plugins.sparql.processor

    def forbidden(*args, **kwargs):
        raise AssertionError("Python SPARQL execution used")

    monkeypatch.setattr(rdflib.plugins.sparql.processor, "evalQuery", forbidden)
    actual = fixture(Graph()).query(QUERIES[0], initBindings={"s": EX.a})
    assert list(actual) == [(Literal("A"),)]


@pytest.mark.parametrize(
    "body",
    [
        "BIND(?hidden AS ?y)",
        "VALUES ?hidden { <urn:bindings:a> }",
        "{ SELECT ?y WHERE { ?hidden <urn:bindings:label> ?y } }",
        "{ SELECT ?hidden ?y WHERE { ?hidden <urn:bindings:label> ?y } }",
        "{ SELECT * WHERE { ?hidden <urn:bindings:label> ?y } }",
    ],
)
@pytest.mark.parametrize("bindings", [{}, {"unused": EX.a}, {"hidden": EX.a}])
def test_optional_in_a_subquery_keeps_its_row_whatever_exists_selects(body, bindings):
    # SPARQL 1.1, sections 12 and 18.5 (LeftJoin): the outer ?hidden is another variable, and
    # OPTIONAL never removes a row. RDFLib loses it for `SELECT ?y` and `SELECT *`.
    query = (
        "SELECT ?hidden ?x WHERE { VALUES ?hidden { <urn:bindings:a> } "
        "{ SELECT ?x WHERE { { BIND(1 AS ?x) FILTER EXISTS { BODY } } "
        'OPTIONAL { ?hidden <urn:bindings:label> "B" } } } }'
    ).replace("BODY", body)
    actual = fixture(Graph()).query(query, initBindings=bindings)
    assert list(actual) == [(EX.a, Literal(1))]


def test_optional_inside_exists_keeps_unmatched_left_without_analysis_retry():
    query = (
        "ASK { VALUES ?s { <urn:bindings:a> } FILTER EXISTS { BIND(1 AS ?x) "
        'OPTIONAL { ?s <urn:bindings:label> "B" } } }'
    )
    bindings = {"unused": EX.a}
    expected = fixture(ReferenceGraph()).query(query, initBindings=bindings)
    actual = fixture(Graph()).query(query, initBindings=bindings)
    assert result_value(actual) == result_value(expected)
