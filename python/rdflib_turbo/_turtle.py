"""RDFLib's Turtle serializers, without text that Turtle reads differently.

RDFLib abbreviates an IRI whenever its own rules split it, and declares any
prefix that is bound. Turtle does not allow a few letters, such as ``µ`` and
``ª``, or prefixes such as ``1``. RDFLib can also split an IRI inside a percent
escape, and declare a namespace that is no IRI. Other readers refuse such a
document, so these terms are full IRIs here.

RDFLib writes numbers and booleans without quotes. It normalizes their text when
it reads them, and we keep it as written, so that short form can have another
meaning: ``1`` for ``"1"^^xsd:boolean`` is an integer. Such a literal is quoted
here.

RDFLib can also write a part of a list twice, and then the document has more
statements than the graph. Everything else is unchanged.
"""

import re

from rdflib import plugin
from rdflib.graph import Graph
from rdflib.plugins.serializers.longturtle import LongTurtleSerializer
from rdflib.plugins.serializers.n3 import N3Serializer
from rdflib.plugins.serializers.trig import TrigSerializer
from rdflib.plugins.serializers.turtle import OBJECT, TurtleSerializer
from rdflib.serializer import Serializer
from rdflib.term import Literal

from ._lists import list_items
from ._literal_text import corrected
from ._rdf12 import TripleTerm

NAME_START = (
    "A-Za-z\u00c0-\u00d6\u00d8-\u00f6\u00f8-\u02ff\u0370-\u037d\u037f-\u1fff\u200c\u200d"
    "\u2070-\u218f\u2c00-\u2fef\u3001-\ud7ff\uf900-\ufdcf\ufdf0-\ufffd\U00010000-\U000effff"
)
NAME_FURTHER = NAME_START + "0-9_\u00b7\u0300-\u036f\u203f\u2040\\-"
_ESCAPED = r"%[0-9A-Fa-f]{2}|\\[_~.\-!$&'()*+,;=/?#@%]"
# PNAME_NS and PNAME_LN of https://www.w3.org/TR/turtle/#sec-grammar-grammar
# Possessive repeats keep no state for each letter of a very long name.
_PREFIXED_NAME = re.compile(
    rf"(?:[{NAME_START}][{NAME_FURTHER}.]*+(?<!\.))?:"
    rf"(?:(?:[{NAME_START}_:0-9]|{_ESCAPED})(?:[{NAME_FURTHER}.:]++|{_ESCAPED})*+(?<!(?<!\\)\.))?"
)
PARTIAL_ESCAPE = re.compile(r"%[0-9A-Fa-f]?$")


class _Permitted:
    def label(self, node, position):
        written = super().label(node, position)
        return corrected(node, written, self._datatype) if isinstance(node, Literal) else written

    def preprocessTriple(self, triple):
        super().preprocessTriple(triple)
        if type(triple[2]) is TripleTerm:
            for node in triple[2].named_nodes():
                self._references[node] += 1

    def _datatype(self, iri):
        return self.get_pname(iri, False) or f"<{iri}>"

    def reset(self):
        super().reset()
        # The names written so far. RDFLib keeps every IRI of the graph as well.
        self._permitted = {}

    def get_pname(self, uri, gen_prefix=True):
        name = self._permitted.get(uri)
        if name is not None:
            return name
        declared = len(self.namespaces)
        name = super().get_pname(uri, gen_prefix)
        if name is None:
            return None
        if _PREFIXED_NAME.fullmatch(name) and not PARTIAL_ESCAPE.search(
            self.namespaces[name.partition(":")[0]]
        ):
            self._permitted[uri] = name
            return name
        if len(self.namespaces) > declared:
            # Declared for this name only, and possibly not a permitted prefix.
            self.namespaces.popitem()
        return None


class _PermittedLists(_Permitted):
    """RDFLib writes the cells of a list again if one was already written by itself.

    That depends on the order of the names of its blank nodes. Only a list that is
    still complete, and whose cells nothing else mentions, is written as one here.
    """

    def isValidList(self, head):
        def is_free(cell, first):
            # RDFLib has checked the first cell.
            return cell not in self._serialized and (first or self._references[cell] == 1)

        return list_items(self.store, head, is_free) is not None


class PermittedTurtleSerializer(_PermittedLists, TurtleSerializer):
    pass


class PermittedLongTurtleSerializer(_PermittedLists, LongTurtleSerializer):
    pass


class PermittedTrigSerializer(_Permitted, TrigSerializer):
    pass


class PermittedN3Serializer(_PermittedLists, N3Serializer):
    """Writes the names inside a formula by the same rules as those outside it."""

    def get_pname(self, uri, gen_prefix=True):
        # The document declares the prefixes, also those of its formulas.
        if self.parent is not None:
            return self.parent.get_pname(uri, gen_prefix)
        return super().get_pname(uri, gen_prefix)

    def p_clause(self, node, position):
        if not isinstance(node, Graph):
            return False
        self.subjectDone(node)
        if position is OBJECT:
            self.write(" ")
        self.write("{")
        self.depth += 1
        type(self)(node, parent=self).serialize(self.stream)
        self.depth -= 1
        self.write(self.indent() + "}")
        return True


PERMITTED = {
    permitted.__bases__[1]: f"rdflib-turbo:{permitted.__name__}"
    for permitted in (
        PermittedTurtleSerializer,
        PermittedLongTurtleSerializer,
        PermittedTrigSerializer,
        PermittedN3Serializer,
    )
}
for _name in PERMITTED.values():
    plugin.register(_name, Serializer, __name__, _name.partition(":")[2])
