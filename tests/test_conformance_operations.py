"""Operation selections preflight through the immutable native owner."""

import pytest
from rdflib import Literal, URIRef
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Dataset, Graph, Store

CURRENT = " \tcurrent\n"
ROW = (URIRef("urn:operation:s"), URIRef("urn:operation:p"), Literal("value"))
UPDATE = 'INSERT DATA { <urn:operation:s> <urn:operation:p> "value" }'


@pytest.mark.parametrize("constructor", [Store, Graph, Dataset])
def test_operations_accept_semantically_equal_selection_and_preserve_owner(constructor):
    owner = constructor(conformance=CURRENT)
    owner.update(UPDATE, conformance="current")
    result = owner.query("ASK { ?s ?p ?o }", conformance="current")
    assert result.askAnswer
    assert result.conformance.requested == CURRENT
    assert result.conformance.policy_id == owner.conformance.policy_id
    assert owner.infer(inference="rdfs", conformance="current") is owner
    assert owner.conformance.requested == CURRENT


@pytest.mark.parametrize("constructor", [Store, Graph, Dataset])
@pytest.mark.parametrize("operation", ["query", "update", "infer"])
@pytest.mark.parametrize(
    ("profile", "error"),
    [("rdf=1.1", NotImplementedError), ("latest", ValueError), (None, TypeError)],
)
def test_invalid_selection_precedes_operation_input(constructor, operation, profile, error):
    owner = constructor()
    # Neither malformed SPARQL nor an invalid inference option should be visited.
    args = () if operation == "infer" else (object(),)
    options = {"inference": object()} if operation == "infer" else {}
    with pytest.raises(error):
        getattr(owner, operation)(*args, **options, conformance=profile)
    assert len(owner) == 0


@pytest.mark.parametrize("constructor", [Store, Graph, Dataset])
@pytest.mark.parametrize("operation", ["query", "update", "infer"])
@pytest.mark.parametrize("profile", ["rdf=1.1", "latest", None])
def test_caught_selection_failure_aborts_prior_transaction_writes(constructor, operation, profile):
    owner = constructor()
    with pytest.raises(RuntimeError, match="closed"):
        with owner.transaction() as transaction:
            transaction.update(UPDATE)
            args = () if operation == "infer" else (object(),)
            with pytest.raises((NotImplementedError, ValueError, TypeError)):
                getattr(transaction, operation)(*args, conformance=profile)
            len(transaction)
    assert len(owner) == 0


@pytest.mark.parametrize("constructor", [Store, Graph, Dataset])
@pytest.mark.parametrize(
    "query",
    [
        "ASK { ?s ?p ?o }",
        "SELECT ?s WHERE { ?s ?p ?o }",
        "CONSTRUCT { ?s ?p ?o } WHERE { ?s ?p ?o }",
        "DESCRIBE <urn:operation:s>",
    ],
)
def test_query_result_captures_policy_for_its_lifetime(constructor, query):
    owner = constructor(conformance=CURRENT)
    owner.update(UPDATE)
    result = owner.query(query)
    policy = result.conformance.policy_id
    if result.graph is not None and constructor is not Store:
        assert result.graph.conformance.requested == CURRENT
    owner.close()
    assert result.conformance.requested == CURRENT
    assert result.conformance.policy_id == policy


@pytest.mark.parametrize("constructor", [Graph, Dataset])
def test_prepared_query_selection_and_namespace_preflight(constructor):
    owner = constructor(conformance=CURRENT)
    query = prepareQuery("ASK { ?s ?p ?o }")
    assert owner.query(query, conformance="current").conformance.requested == CURRENT

    class Namespaces:
        def items(self):
            raise AssertionError("namespaces visited before profile preflight")

    for operation in (owner.query, owner.update):
        with pytest.raises(NotImplementedError):
            operation(object(), initNs=Namespaces(), conformance="rdf=1.1")


def test_inference_delta_selection_precedes_destination_and_retains_policy():
    dataset = Dataset(conformance=CURRENT)
    dataset.default_graph.add(ROW)
    with pytest.raises(NotImplementedError):
        dataset.infer_delta(destination=object(), conformance="rdf=1.1")
    delta = dataset.infer_delta(inference="rdfs", conformance="current")
    assert delta.conformance.requested == CURRENT
