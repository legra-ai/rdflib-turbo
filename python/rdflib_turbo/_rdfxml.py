"""RDFLib's RDF/XML serializers, without the names that XML's grammar forbids.

RDFLib allows names in RDF/XML that no XML parser reads, such as ``µm`` and
``a%20b``, and prefixes such as ``1``. Here such an IRI is split later, or gets
another prefix. An IRI that cannot be split at all raises ``ValueError``, as in
RDFLib, but before anything is written. Everything else is unchanged.
"""

import re
from xml.sax.saxutils import escape

from rdflib import RDF, plugin
from rdflib.plugins.serializers.rdfxml import PrettyXMLSerializer, XMLSerializer
from rdflib.serializer import Serializer

from ._turtle import NAME_FURTHER, NAME_START, PARTIAL_ESCAPE

# NCName of https://www.w3.org/TR/xml-names/#NT-NCName
_NCNAME = re.compile(rf"[{NAME_START}_][{NAME_FURTHER}.]*+")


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


class PermittedPrettyXMLSerializer(PrettyXMLSerializer):
    def __init__(self, store):
        super().__init__(_XmlGraph(store))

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
