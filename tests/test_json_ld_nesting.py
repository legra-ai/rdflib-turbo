"""JSON-LD nests up to the documented number of JSON levels, and deeper input raises.

Earlier releases overflowed the native stack, which kills the interpreter. Every
case therefore runs in a process of its own, on a thread with a small stack.
"""

import subprocess
import sys

import pytest

LIMIT = 2_048
SCRIPT = """
import sys
import threading
import rdflib_turbo

data = sys.stdin.read()
dataset = rdflib_turbo.Dataset()


def parse():
    try:
        dataset.parse(data=data, format="json-ld")
    except Exception as error:
        print(type(error).__name__, len(dataset))
    else:
        print("parsed", len(dataset))


threading.stack_size(256 * 1024)
thread = threading.Thread(target=parse)
thread.start()
thread.join()
"""


def objects(levels):
    return '{"urn:p":' * levels + "1" + "}" * levels


def arrays(levels):
    return '{"urn:p":' + "[" * (levels - 1) + "1" + "]" * (levels - 1) + "}"


def lists(levels):
    # Each list is an object and an array, inside the object of the node. An
    # even number of levels gets an array around the outermost list.
    pairs, odd = divmod(levels - 1, 2)
    opening, closing = "[" * odd + '{"@list":[' * pairs, "]}" * pairs + "]" * odd
    return f'{{"urn:p":{opening}1{closing}}}'


def json_values(levels):
    nested = "[" * (levels - 2) + "1" + "]" * (levels - 2)
    return f'{{"urn:p":{{"@type":"@json","@value":{nested}}}}}'


def contexts(levels):
    # Every node object has a context of its own, and uses it. The innermost
    # context is one level deeper than its node.
    nodes = range(levels - 1)
    opening = "".join(f'{{"@context":{{"p{n}":"urn:p{n}"}},"p{n}":' for n in nodes)
    return opening + "1" + "}" * len(nodes)


SHAPES = (objects, arrays, lists, json_values, contexts)


def outcome(document):
    result = subprocess.run(
        [sys.executable, "-c", SCRIPT],
        input=document,
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert result.returncode == 0, result.stderr[-2_000:]
    return result.stdout.split()


@pytest.mark.parametrize("shape", SHAPES)
def test_the_documented_number_of_levels_reads(shape):
    assert outcome(shape(LIMIT))[0] == "parsed"


@pytest.mark.parametrize("levels", (LIMIT + 1, 5_000, 20_000))
@pytest.mark.parametrize("shape", SHAPES)
def test_deeper_input_raises_and_stores_nothing(shape, levels):
    # As for other syntax errors.
    assert outcome(shape(levels)) == ["ValueError", "0"]


@pytest.mark.parametrize(
    "document",
    [arrays(1 + 900), lists(1 + 2 * 400), json_values(2 + 2_000)],
    ids=("arrays", "lists", "json values"),
)
def test_the_depths_that_rdflib_reads_are_read(document):
    assert outcome(document)[0] == "parsed"


@pytest.mark.parametrize(
    ("terms", "expected"), [(131_072, ["parsed", "2"]), (131_073, ["ValueError", "0"])]
)
def test_a_context_has_at_most_131_072_terms(terms, expected):
    context = ",".join(f'"t{n}":"urn:t{n}"' for n in range(terms))
    document = f'{{"@context":{{{context}}},"t1":1,"t{terms - 1}":2}}'
    assert outcome(document) == expected


@pytest.mark.parametrize(("part", "expected"), [("v", "parsed"), ("v" * 100, "ValueError")])
def test_contexts_that_outgrow_the_document_raise_and_store_nothing(part, expected):
    # A relative `@vocab` is added to the one around it, so the text of all of
    # them grows with the square of the depth.
    levels = LIMIT - 4
    opening = f'{{"@context":{{"@vocab":"{part}"}},"p":' * levels
    nested = f"{opening}1{'}' * levels}"
    document = f'{{"@context":{{"@vocab":"urn:"}},"@graph":[{{"q":1}},{nested}]}}'
    result, statements = outcome(document)
    assert result == expected
    assert (statements == "0") == (expected == "ValueError")


def test_a_long_vocabulary_with_many_names_raises_and_stores_nothing():
    vocabulary = "urn:" + "v" * 500_000
    names = ",".join(f'"n{n}":1' for n in range(400))
    document = f'{{"@context":{{"@vocab":"{vocabulary}"}},"@graph":[{{"urn:q":1}},{{{names}}}]}}'
    assert outcome(document) == ["ValueError", "0"]


def test_a_large_document_of_short_names_and_a_long_literal_read():
    values = 200_000
    base = "http://example.org/" + "b" * 400 + "/"
    links = ",".join(f'{{"@id":"{n}"}}' for n in range(values))
    document = f'{{"@context":{{"@base":"{base}"}},"urn:p":[{links}],"urn:q":"{"x" * 20_000_000}"}}'
    assert outcome(document) == ["parsed", str(values + 1)]
