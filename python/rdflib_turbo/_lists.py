"""Which RDF lists can be written in the short form of a syntax without losing anything."""

from collections import Counter

from rdflib import RDF
from rdflib.term import BNode

from ._rdf12 import TripleTerm

# Looking a name up in RDFLib's namespace takes longer than comparing it.
_FIRST, _REST, _NIL = RDF.first, RDF.rest, RDF.nil


def mentions(graph):
    """How many statements have each blank node as object, or more if it needs its name."""
    return Counter(_mentioned(graph))


def _mentioned(graph):
    for node in graph.objects():
        if isinstance(node, BNode):
            yield node
        elif type(node) is TripleTerm:  # An isinstance() of this class is slow.
            yield from node.named_nodes()


def list_items(graph, head, is_free):
    """The items of the list that starts at `head`, or None if it needs all its statements.

    The short form has no names for the cells and nothing but one item for each. The
    function `is_free` says of a cell whether it is still to be written, and whether
    nothing but the list mentions it. Its second argument is true for the first cell.
    """
    items, cells = [], set()
    cell = head
    while cell != _NIL:
        if not isinstance(cell, BNode) or cell in cells or not is_free(cell, not cells):
            return None
        cells.add(cell)
        item = following = None
        for name, value in graph.predicate_objects(cell):
            if item is None and name == _FIRST:
                item = value
            elif following is None and name == _REST:
                following = value
            else:
                return None
        if item is None or following is None:
            return None
        items.append(item)
        cell = following
    return items
