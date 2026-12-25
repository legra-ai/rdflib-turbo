"""What N3 input gives today, recorded with rdflib-turbo 0.2.32.

This is a record, not a specification. RDFLib keeps a formula as a QuotedGraph
and reads variables; here a Graph loses the contents of a formula and variables
are refused. A new N3 parser is expected to change entries, and each change has
to show up here.
"""

import itertools
import json
from pathlib import Path

import pytest
from rdflib_turbo import Dataset, Graph

RECORD = Path(__file__).parent / "fixtures" / "n3_behaviour_0_2_32.json"
CASES = json.loads(RECORD.read_text())
CONTAINERS = {"graph": Graph, "dataset": Dataset}


def shown(term):
    return "" if term is None else term.n3().replace("<urn:e:", "<:")


def canonical(statements):
    """Sorted statements under the blank node names that sort first."""
    nodes = sorted({term for row in statements for term in row if term.startswith("_:")})
    numbered = [f"_:{number}" for number in range(len(nodes))]
    namings = (dict(zip(nodes, order)) for order in itertools.permutations(numbered))
    return min(
        sorted(" ".join(naming.get(term, term) for term in row) for row in statements)
        for naming in namings
    )


@pytest.mark.parametrize("name", CASES)
@pytest.mark.parametrize("container", CONTAINERS)
def test_n3_input_gives_what_it_gave_in_0_2_32(container, name):
    data = "@prefix : <urn:e:> .\n" + CASES[name]["text"]
    expected = CASES[name][container]
    graph = CONTAINERS[container]()
    if isinstance(expected, str):
        with pytest.raises(ValueError) as error:
            graph.parse(data=data, format="n3")
        assert f"{type(error.value).__name__}: {error.value}" == expected
        assert len(graph) == 0
        return
    graph.parse(data=data, format="n3")
    rows = graph.quads() if container == "dataset" else graph
    assert canonical([[shown(term) for term in row] for row in rows]) == expected
