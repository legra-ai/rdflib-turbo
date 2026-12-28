"""RDFLib's RDF/XML serializers, without the names that XML's grammar forbids.

RDFLib allows names in RDF/XML that no XML parser reads, such as ``µm`` and
``a%20b``, and prefixes such as ``1``. Here such an IRI is split later, or gets
another prefix. An IRI that cannot be split at all raises ``ValueError``, as in
RDFLib, but before anything is written. Everything else is unchanged.
"""

import re
from xml.sax.saxutils import escape

from rdflib import RDF, plugin
from rdflib.plugins.parsers.RDFVOC import RDFVOC
from rdflib.plugins.serializers.rdfxml import PrettyXMLSerializer, XMLSerializer, fix
from rdflib.serializer import Serializer
from rdflib.term import BNode, URIRef

from ._lists import list_items, mentions
from ._turtle import NAME_FURTHER, NAME_START, PARTIAL_ESCAPE

# NCName of https://www.w3.org/TR/xml-names/#NT-NCName
_NCNAME = re.compile(rf"[{NAME_START}_][{NAME_FURTHER}.]*+")


_FIRST, _REST = RDF.first, RDF.rest


class _XmlNames:
    """The names of one document. RDFLib's manager keeps every IRI as well."""

    def __init__(self, manager):
        self._manager = manager
        self._names = {}
        # The prefixes that only this document declares.
        self._prefixes = {}

    def __getattr__(self, name):
        return getattr(self._manager, name)

    def compute_qname_strict(self, uri, generate=True):
        name = self._names.get(uri)
        if name is None:
            prefix, namespace, local = self._manager.compute_qname_strict(uri, generate)
            if not _NCNAME.fullmatch(local):
                namespace, local = self._split(uri)
                prefix = self._manager.store.prefix(namespace)
            if prefix is None or (prefix and not _NCNAME.fullmatch(prefix)):
                prefix = self._prefix(namespace)
            # RDFLib writes the namespace as it is.
            name = self._names[uri] = (prefix, escape(namespace), local)
        return name

    def qname_strict(self, uri):
        prefix, _, local = self.compute_qname_strict(uri)
        return f"{prefix}:{local}" if prefix else local

    def _split(self, uri):
        for name in _NCNAME.finditer(uri):
            if name.end() == len(uri):
                break
        else:
            raise ValueError(f"RDF/XML cannot contain the predicate or type {uri}")
        for start in range(name.start(), len(uri)):
            namespace = uri[:start]
            if _NCNAME.match(uri, start) and not PARTIAL_ESCAPE.search(namespace):
                return type(uri)(namespace), uri[start:]
        raise ValueError(f"RDF/XML cannot contain the predicate or type {uri}")

    def _prefix(self, namespace):
        prefix = self._prefixes.get(namespace)
        number = len(self._prefixes)
        while prefix is None:
            number += 1
            # Not `ns1`, which RDFLib may still bind for the next name.
            if self._manager.store.namespace(f"p{number}") is None:
                prefix = self._prefixes[namespace] = f"p{number}"
        return prefix


class _XmlGraph:
    """The graph to write, with the names that its document can contain."""

    def __init__(self, graph):
        self._graph = graph
        self.namespace_manager = _XmlNames(graph.namespace_manager)

    def __getattr__(self, name):
        return getattr(self._graph, name)

    def __contains__(self, triple):
        return triple in self._graph


class PermittedXMLSerializer(XMLSerializer):
    def __init__(self, store):
        super().__init__(_XmlGraph(store))

    @staticmethod
    def check(graph):
        _check(graph, set(graph.predicates()))


class _CompleteXmlGraph(_XmlGraph):
    """Makes RDFLib's serializer write every blank node, and only complete lists as such.

    RDFLib reads the subjects twice: for the nodes that nothing mentions, and for the
    rest. Its loop for the blank nodes that are left writes another node instead, so
    they are written at the end of the second reading.
    """

    def __init__(self, graph, serializer):
        super().__init__(graph)
        self._serializer = serializer
        self._readings = 0
        self._mentions = None

    def subjects(self, *pattern, **options):
        node = None
        for node in self._graph.subjects(*pattern, **options):
            yield node
        if pattern or options:
            return
        self._readings += 1
        if self._readings == 2:
            # The last one is the node that RDFLib writes.
            remaining = {node: None, **dict.fromkeys(self._graph.subjects())}
            for wanted in (lambda other: other is node, self._starts_no_list, None):
                for subject in filter(wanted, remaining):
                    if isinstance(subject, BNode):
                        self._serializer.subject(subject, 1)

    def _starts_no_list(self, node):
        return (node, _REST, None) not in self._graph

    def objects(self, subject=None, predicate=None, unique=False):
        if predicate == _FIRST and not self._is_collection(subject):
            return iter(())
        return self._graph.objects(subject, predicate, unique)

    def _is_collection(self, head):
        cells = []

        def is_free(cell, first):
            cells.append(cell)
            return self._is_unwritten(cell)

        items = list_items(self._graph, head, is_free)
        if not items or not all(isinstance(item, (BNode, URIRef)) for item in items):
            return False
        # RDFLib marks only the first cell as written.
        self._serializer.written.update(dict.fromkeys(cells[1:], 1))
        return True

    def _is_unwritten(self, node):
        if self._mentions is None:
            self._mentions = mentions(self._graph)
        return self._mentions[node] == 1 and node not in self._serializer.written


class PermittedPrettyXMLSerializer(PrettyXMLSerializer):
    def __init__(self, store):
        super().__init__(_CompleteXmlGraph(store, self))

    @property
    def written(self):
        return self._PrettyXMLSerializer__serialized

    def subject(self, subject, depth=None):
        # Only the items of a collection have no depth. RDFLib leaves out one that is
        # already written.
        if depth is None and isinstance(subject, BNode) and subject in self.written:
            self.writer.push(RDFVOC.Description)
            self.writer.attribute(RDFVOC.nodeID, fix(subject))
            self.writer.pop(RDFVOC.Description)
        else:
            super().subject(subject, depth or 1)

    @staticmethod
    def check(graph):
        _check(graph, set(graph.predicates()).union(graph.objects(None, RDF.type)))


def _check(graph, terms):
    names = _XmlNames(graph.namespace_manager)
    for term in terms:
        names.compute_qname_strict(term)


PERMITTED = {
    XMLSerializer: "rdflib-turbo:PermittedXMLSerializer",
    PrettyXMLSerializer: "rdflib-turbo:PermittedPrettyXMLSerializer",
}
for _name in PERMITTED.values():
    plugin.register(_name, Serializer, __name__, _name.partition(":")[2])
