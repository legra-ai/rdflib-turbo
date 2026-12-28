"""RDFLib's JSON-LD serializer, without values and nodes that lose their meaning.

RDFLib writes the doubles INF, -INF and NaN as ``Infinity``, ``-Infinity`` and
``NaN``, or as ``null`` when orjson is installed. No JSON parser has to read the
former, and the latter loses the value. Here they are strings with their
datatype.

With a context, RDFLib writes text that is no number, such as ``"x"^^xsd:double``,
as a plain string. Here it keeps its datatype.

RDFLib writes a list once for every node that mentions it, and leaves out blank
nodes that only mention each other. Here every statement is written once.
Everything else is unchanged.
"""

import math
from importlib.util import find_spec, module_from_spec
from itertools import islice

from rdflib import RDF, XSD, plugin
from rdflib.plugins.serializers.jsonld import Converter, JsonLDSerializer
from rdflib.plugins.shared.jsonld.keys import ID, LIST, VOCAB
from rdflib.serializer import Serializer
from rdflib.term import BNode, Literal, URIRef

from ._lists import list_items, mentions
from ._literal_text import PYTHON_NAMES

_NATIVE = {XSD.boolean, XSD.integer, XSD.double}


_REST = RDF.rest


def _is_json(value):
    # owlrl and other applications bind xsd:double to Decimal, which is no JSON.
    return isinstance(value, int) or (isinstance(value, float) and math.isfinite(value))


class _TermsForLists:
    """A context whose terms for lists are found only for the items they can hold."""

    def __init__(self, context, items):
        self._context = context
        self._items = items

    def __getattr__(self, name):
        return getattr(self._context, name)

    def find_term(self, *arguments, **options):
        term = self._context.find_term(*arguments, **options)
        if not term or LIST not in term.container:
            return term
        if self._items is None or not all(self._holds(term.type, item) for item in self._items):
            return None
        return term

    @staticmethod
    def _holds(coercion, item):
        if not coercion:
            return True
        if coercion in (ID, VOCAB):
            return not isinstance(item, Literal)
        return isinstance(item, Literal) and str(item.datatype) == coercion


class _CompleteConverter(Converter):
    def convert(self, graph):
        self._whole = graph
        self._full_context = self.context
        terms = self.context.terms.values()
        self._has_list_terms = any(LIST in term.container for term in terms)
        result = super().convert(graph)
        # An object with only "@graph" is the default graph if it is the whole document,
        # but a graph without a name if it is in a list.
        key = self.context.graph_key
        if isinstance(result, list) and result and result[0].keys() == {key}:
            return result[0][key] + result[1:]
        return result

    def from_graph(self, graph):
        nodes = self._nodes = {}
        listed = self._listed = set()
        self._latest = None
        mentioned = self._mentions = mentions(graph)
        subjects = [node for node in set(graph.subjects()) if isinstance(node, (BNode, URIRef))]
        cells = set(graph.subjects(_REST))
        for wanted in (
            lambda node: isinstance(node, URIRef) or node not in mentioned,
            # RDFLib leaves out blank nodes that no other node leads to.
            lambda node: node not in cells and node.n3() not in nodes,
            lambda node: node not in listed and node.n3() not in nodes,
        ):
            for subject in subjects:
                if wanted(subject):
                    self.process_subject(graph, subject, nodes)
        return list(nodes.values())

    def to_collection(self, graph, node):
        # RDFLib asks twice for the list that it is writing.
        if self._latest is None or self._latest[0] is not node:
            items, cells = self._list(graph, node)
            self._listed.update(cells)
            self._latest = node, items
        return self._latest[1]

    def _list(self, graph, node):
        cells = []

        def is_free(cell, first):
            cells.append(cell)
            return cell.n3() not in self._nodes and self._has_one_mention(graph, cell)

        items = list_items(graph, node, is_free)
        return items, () if items is None else cells

    def _has_one_mention(self, graph, cell):
        if self._mentions[cell] != 1:
            return False
        if not self._whole.context_aware:
            return True
        # A blank node has the same name in every graph of a dataset.
        mentions = islice(self._whole.quads((None, None, cell, None)), 2)
        homes = {home for *_, home in self._whole.quads((cell, None, None, None))}
        return len(set(mentions)) == 1 and len(homes) == 1

    def add_to_node(self, graph, s, p, o, s_node, nodemap):
        previous = self.context
        if not self._has_list_terms:
            return super().add_to_node(graph, s, p, o, s_node, nodemap)
        # A term for lists has the items of one list as its value.
        single = sum(1 for _ in islice(graph.objects(s, p), 2)) == 1
        items = self._list(graph, o)[0] if single else None
        self.context = _TermsForLists(self._full_context, items)
        try:
            super().add_to_node(graph, s, p, o, s_node, nodemap)
        finally:
            self.context = previous

    def to_raw_value(self, graph, s, o, nodemap):
        if isinstance(o, Literal) and o.datatype in _NATIVE and not _is_json(o.value):
            return {
                self.context.type_key: self.context.to_symbol(o.datatype),
                self.context.value_key: PYTHON_NAMES.get(str(o), str(o)),
            }
        return super().to_raw_value(graph, s, o, nodemap)


# RDFLib's serializer finds its converter by name in its module. This is a second
# copy of that module, so RDFLib's own serializer stays as it is.
_spec = find_spec(JsonLDSerializer.__module__)
_module = module_from_spec(_spec)
_spec.loader.exec_module(_module)
_module.Converter = _CompleteConverter


class PermittedJsonLDSerializer(_module.JsonLDSerializer):
    pass


PERMITTED = {JsonLDSerializer: "rdflib-turbo:PermittedJsonLDSerializer"}
plugin.register(
    PERMITTED[JsonLDSerializer], Serializer, __name__, PermittedJsonLDSerializer.__name__
)
