"""RDFLib's RDF/XML serializers, without the names that XML's grammar forbids.

RDFLib allows names in RDF/XML that no XML parser reads, such as ``µm`` and
``a%20b``, and prefixes such as ``1``. Here such an IRI is split later, or gets
another prefix. An IRI that cannot be split at all raises ``ValueError``, as in
RDFLib, but before anything is written.

RDFLib leaves out base directions, and writes triple terms as IRIs. Here they are
``its:dir`` and ``rdf:parseType="Triple"`` of RDF/XML 1.2, whose version the first
element of such a document announces. Everything else is unchanged.
"""

import re
from codecs import getincrementalencoder
from xml.sax.saxutils import escape, quoteattr

from rdflib import RDF, plugin
from rdflib.plugins.parsers.RDFVOC import RDFVOC
from rdflib.plugins.serializers.rdfxml import (
    ESCAPE_ENTITIES,
    PrettyXMLSerializer,
    XMLSerializer,
    fix,
)
from rdflib.serializer import Serializer
from rdflib.term import BNode, Literal, URIRef

from ._lists import list_items, mentions
from ._rdf12 import DirectionalLiteral, TripleTerm
from ._rdf12_output import RDF12_TERMS, first_terms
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

    def unused(self, prefix):
        """This prefix, with a number if the graph has bound it."""
        name, number = prefix, 0
        while self._manager.store.namespace(name) is not None:
            number += 1
            name = f"{prefix}{number}"
        return name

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


class _AnnouncingStream:
    """Writes the attributes of RDF/XML 1.2 after the name of the first element."""

    def __init__(self, stream, encoding, attributes):
        encoder = getincrementalencoder(encoding)()
        encoder.encode(" ")  # A byte order mark comes only once.
        self._start, self._declaration, self._attributes = map(
            encoder.encode, ("<", "<?", attributes)
        )
        self._stream = stream

    def write(self, data):
        self._stream.write(data)
        # The XML declaration can follow a byte order mark.
        if data.startswith(self._start) and not data.startswith(self._declaration):
            self._stream.write(self._attributes)
            self.write = self._stream.write


class _Rdf12Xml:
    """Base directions and triple terms for both serializers."""

    def serialize(self, stream, base=None, encoding=None, rdf12=None, **args):
        self._its = None
        names = self.store.namespace_manager
        if rdf12 is None:
            rdf12 = any(first_terms(self.store._graph, whole=False))
        if rdf12:
            self._its = names.unused("its")
            attributes = (
                f'\n   rdf:version="1.2"\n   xmlns:{self._its}="http://www.w3.org/2005/11/its"'
                f'\n   {self._its}:version="2.0"\n'
            )
            stream = _AnnouncingStream(stream, self._document_encoding(encoding), attributes)
        super().serialize(stream, base, encoding, **args)

    def predicate(self, predicate, object, depth=1):
        if type(object) not in RDF12_TERMS:
            super().predicate(predicate, object, depth)
        elif self._its is None:
            raise RuntimeError("The graph changed while it was written: it got an RDF 1.2 term")
        else:
            self._write_element(self._element(predicate, object, ""), depth)

    def _element(self, predicate, term, declaration=None):
        names = self.store.namespace_manager
        prefix, namespace, _ = names.compute_qname_strict(predicate)
        name = names.qname_strict(predicate)
        if declaration is None:
            # The first element declares only the names of the graph's own statements.
            declaration = f' xmlns{":" if prefix else ""}{prefix}="{namespace}"'
        attributes, content = self._object(term)
        return f"<{name}{declaration}{attributes}>{content}</{name}>"

    def _object(self, term):
        if isinstance(term, TripleTerm):
            node = self._reference(term.subject, "about")
            inner = self._element(term.predicate, term.object)
            return (
                ' rdf:parseType="Triple"',
                f"<rdf:Description{node}>{inner}</rdf:Description>",
            )
        if not isinstance(term, Literal):
            return self._reference(term, "resource"), ""
        attributes = f' xml:lang="{term.language}"' if term.language else ""
        if isinstance(term, DirectionalLiteral):
            attributes += f' {self._its}:dir="{term.direction.value}"'
        if term.datatype:
            attributes += f" rdf:datatype={quoteattr(term.datatype)}"
        return attributes, escape(term, ESCAPE_ENTITIES)

    def _reference(self, node, attribute):
        if isinstance(node, BNode):
            return f' rdf:nodeID="{fix(node)}"'
        return f" rdf:{attribute}={quoteattr(self.relativize(node))}"


class PermittedXMLSerializer(_Rdf12Xml, XMLSerializer):
    def __init__(self, store):
        super().__init__(_XmlGraph(store))

    def _document_encoding(self, encoding):
        # RDFLib ignores the one that a caller asks for.
        return self.encoding

    def _write_element(self, element, depth):
        self.write(f"{'  ' * depth}{element}\n")

    @staticmethod
    def check(graph):
        return _check(graph, set(graph.predicates()))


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
        objects = self._graph.objects(subject, predicate, unique)
        if predicate == RDF.type:
            # RDFLib writes one of these as the name of an element.
            return (term for term in objects if type(term) not in RDF12_TERMS)
        return objects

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


class PermittedPrettyXMLSerializer(_Rdf12Xml, PrettyXMLSerializer):
    def __init__(self, store):
        super().__init__(_CompleteXmlGraph(store, self))

    def _document_encoding(self, encoding):
        return encoding or "utf-8"

    def _write_element(self, element, depth):
        writer = self.writer
        writer.text("")  # Closes the start of the node.
        writer.stream.write(f"\n{writer.indent}{element}")
        writer.parent = True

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
        return _check(graph, set(graph.predicates()).union(graph.objects(None, RDF.type)))


def _check(graph, terms):
    names = _XmlNames(graph.namespace_manager)
    directed, triple = first_terms(graph, whole=False)
    if triple:
        for term in graph.objects():
            while isinstance(term, TripleTerm):
                terms.add(term.predicate)
                term = term.object
    for term in terms:
        if type(term) not in RDF12_TERMS:
            names.compute_qname_strict(term)
    # The writer need not look for them again.
    return {"rdf12": bool(directed or triple)}


PERMITTED = {
    XMLSerializer: "rdflib-turbo:PermittedXMLSerializer",
    PrettyXMLSerializer: "rdflib-turbo:PermittedPrettyXMLSerializer",
}
for _name in PERMITTED.values():
    plugin.register(_name, Serializer, __name__, _name.partition(":")[2])
