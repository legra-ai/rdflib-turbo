"""``bnode_context`` shares blank nodes between N-Triples and N-Quads documents, as in RDFLib."""

import pytest
import rdflib
from rdflib import BNode, Literal, URIRef
from rdflib.exceptions import ParserError
from rdflib_turbo import Dataset, Graph

OLD = (URIRef("urn:old"), URIRef("urn:p"), Literal("kept"))
TRIPLES = '_:a <urn:p> _:b .\n_:b <urn:p> "x"@en-GB .\n<urn:s> <urn:p> "01" .\n'
QUADS = '_:a <urn:p> _:b _:g .\n_:b <urn:p> "x" .\n<urn:s> <urn:p> _:a <urn:g> .\n'
CASES = [
    (kinds, syntax, text)
    for kinds in ((rdflib.Graph, Graph), (rdflib.Dataset, Dataset))
    for syntax, text in (
        ("nt", TRIPLES),
        ("nt11", TRIPLES),
        ("application/n-triples", TRIPLES),
        ("nquads", QUADS),
        ("application/n-quads", QUADS),
    )
]


def rows(graph, names):
    """The statements, with each blank node under its name in the documents."""
    known = {node: name for name, node in names.items()}
    statements = graph.quads() if isinstance(graph, rdflib.Dataset) else graph
    return sorted(
        tuple(
            f"_:{known.get(term, '?')}" if isinstance(term, BNode) else str(term)
            for term in (getattr(part, "identifier", part) for part in row)
        )
        for row in statements
    )


@pytest.mark.parametrize(("kinds", "syntax", "text"), CASES)
@pytest.mark.parametrize("given", ({}, {"a": BNode("mine")}))
def test_two_documents_share_their_blank_nodes(kinds, syntax, text, given):
    outcomes = []
    for kind in kinds:
        graph, names = kind(), dict(given)
        graph.add(OLD)
        graph.parse(data=text, format=syntax, bnode_context=names)
        first = dict(names)
        graph.parse(data=text.replace('"x"', '"y"'), format=syntax, bnode_context=names)
        assert names == first
        assert names.items() >= given.items()
        assert all(isinstance(node, BNode) for node in names.values())
        outcomes.append((sorted(names), rows(graph, names)))
    assert outcomes[0] == outcomes[1]
    assert not any("_:?" in row for row in outcomes[1][1])


@pytest.mark.parametrize(("kinds", "syntax", "text"), CASES)
@pytest.mark.parametrize("options", ({"skolemize": True}, {"bnode_context": None}))
def test_the_other_values_are_those_of_rdflib(kinds, syntax, text, options):
    expected, found = (
        rows(kind().parse(data=text, format=syntax, **options), {}) for kind in kinds
    )
    assert found == expected


@pytest.mark.parametrize("syntax", ("nt", "nquads"))
def test_a_broken_document_changes_nothing(syntax):
    graph = Dataset()
    graph.add(OLD)
    with pytest.raises(ParserError):
        graph.parse(data=TRIPLES + "broken", format=syntax, bnode_context={})
    assert len(graph) == 1


@pytest.mark.parametrize("syntax", ("nt", "nquads"))
def test_an_unknown_option_is_an_error(syntax):
    with pytest.raises(TypeError, match="Unsupported native parser options"):
        Graph().parse(data=TRIPLES, format=syntax, bnode_context={}, nope=1)
