"""One query gives the same rows, whatever way the engine takes to it.

A query as text goes through the optimizer. One with ``initBindings`` doesn't, and one from
``prepareQuery`` is read from RDFLib's own algebra.
"""

import importlib.util
import os
from collections import Counter
from pathlib import Path
from random import Random

import pytest
from rdflib import Literal
from rdflib.plugins.sparql import prepareQuery
from rdflib_turbo import Graph


def load_generator():
    # CI runs the tests isolated from their folder, so an import by name fails.
    path = Path(__file__).with_name("query_generator.py")
    spec = importlib.util.spec_from_file_location("query_generator", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


generator_module = load_generator()
OTHERS = generator_module.OTHERS
SUBJECTS = generator_module.SUBJECTS
TERMS = generator_module.TERMS
QueryGenerator = generator_module.QueryGenerator
# RANDOM_QUERY_SEEDS=5000 compares more of them.
SEEDS = range(int(os.environ.get("RANDOM_QUERY_SEEDS", "200")))
FORMS = [
    *("BIND(", "VALUES", "OPTIONAL", "UNION", "MINUS", "{ SELECT", "DISTINCT", "FILTER("),
    *("EXISTS", "NOT EXISTS", "&&", "||", "(! ", " < ", " >= ", "?given"),
]


def test_the_seeds_give_every_form_of_query():
    queries = [QueryGenerator(seed).query() for seed in range(200)]
    queries += [QueryGenerator(seed, given=True).query() for seed in range(200)]
    count = {form: sum(form in query for query in queries) for form in FORMS}
    count |= {term: sum(term in query for query in queries) for term in TERMS}
    assert min(count.values()) >= 5, count


def as_written(term):
    # RDFLib's own reader turns "Z" into "+00:00", or leaves it out.
    (value,) = Graph().query(f"SELECT ?x {{ BIND({term} AS ?x) }}").bindings
    (value,) = value.values()
    return value


def rows(graph, query, bindings=None):
    return Counter(
        tuple(sorted((str(name), term.n3()) for name, term in row.items() if name != "given"))
        for row in graph.query(query, initBindings=bindings).bindings
    )


@pytest.mark.parametrize("seed", SEEDS)
def test_a_value_that_the_query_does_not_use_changes_nothing(seed):
    generator = QueryGenerator(seed)
    graph, query = Graph().parse(data=generator.data(), format="turtle"), generator.query()
    if "MINUS" not in query:  # There a given value counts as a shared variable, as in RDFLib.
        assert rows(graph, query, {"unused": Literal(1)}) == rows(graph, query), query


@pytest.mark.parametrize("seed", SEEDS)
def test_a_prepared_query_gives_the_rows_of_its_text(seed):
    # A calculation or a function in a prepared query is refused with a clear error, so there
    # is none here.
    generator = QueryGenerator(seed, calculate=False)
    graph, query = Graph().parse(data=generator.data(), format="turtle"), generator.query()
    expected = rows(graph, query)
    assert rows(graph, prepareQuery(query)) == expected, query
    if "MINUS" not in query:
        assert rows(graph, prepareQuery(query), {"unused": Literal(1)}) == expected, query


@pytest.mark.parametrize("calculate", [True, False])
@pytest.mark.parametrize("seed", SEEDS)
def test_a_given_value_gives_the_rows_of_the_query_with_that_term(seed, calculate):
    generator = QueryGenerator(seed, calculate=calculate, given=True)
    graph, query = Graph().parse(data=generator.data(), format="turtle"), generator.query()
    term = Random(seed).choice([term for term in TERMS if term not in OTHERS] + SUBJECTS)
    expected, given = rows(graph, query.replace("?given", term)), {"given": as_written(term)}
    assert rows(graph, query, given) == expected, (query, term)
    if not calculate:
        assert rows(graph, prepareQuery(query), given) == expected, (query, term)
