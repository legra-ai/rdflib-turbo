"""SPARQL results as JSON and XML, with the RDF 1.2 terms that RDFLib leaves out or refuses.

RDFLib reads and writes ``"x"@ar--rtl`` as ``"x"@ar``. SPARQL 1.2 has ``its:dir`` for the
direction and ``triple`` for a triple term, in both formats. ``_results`` chooses these classes
for our results.

As XML, RDFLib writes zeros (also a duration) and ``false`` without their text, and a carriage
return as it is, which every XML reader takes for a line feed. Both are right here. All other
results have the same text as RDFLib's.
"""

import logging
from contextlib import contextmanager
from xml.dom import XML_NAMESPACE
from xml.sax.saxutils import XMLGenerator

from rdflib import RDF
from rdflib.plugins.sparql.results import jsonresults, xmlresults
from rdflib.term import Literal, URIRef, Variable

from ._rdf12 import DirectionalLiteral, TripleTerm, term_record
from ._rdf12_output import RDF12_TERMS, second_copy
from ._results import Result

_ITS = "http://www.w3.org/2005/11/its"
_SPARQL = xmlresults.SPARQL_XML_NAMESPACE
_ELEMENT = xmlresults.RESULTS_NS_ET
_URI, _LITERAL, _TRIPLE = (_ELEMENT + name for name in ("uri", "literal", "triple"))
_LANGUAGE = f"{{{XML_NAMESPACE}}}lang"
_DIRECTION = f"{{{_ITS}}}dir"
_LANG_STRING = str(RDF.langString)
_DIR_LANG_STRING = f"{RDF}dirLangString"
_PARTS = ("subject", "predicate", "object")

_log = logging.getLogger(__name__)


def _described(text, datatype, language, direction):
    """A literal with a direction, or with both a language and a datatype."""
    if language and direction is not None and datatype in (None, "", _DIR_LANG_STRING):
        return DirectionalLiteral(text, language, direction)
    if language and direction is None and datatype == _LANG_STRING:
        return Literal(text, lang=language)
    if not language and direction is not None:
        # As in our other readers.
        _log.warning("The direction %r of %r is ignored: it has no language", direction, text)
    # RDFLib refuses a language with any other datatype.
    return Literal(text, datatype=datatype or None, lang=language)


class Rdf12JSONResultSerializer(jsonresults.JSONResultSerializer):
    def _bindingToJSON(self, row):
        # RDFLib makes each term twice.
        return {
            name: term_record(term)
            if type(term) in RDF12_TERMS
            else jsonresults.termToJSON(self, term)
            for name, term in row.items()
            if term is not None
        }


def _json_term(value):
    # The common kinds here, because a second call for each term costs several percent.
    kind = value["type"]
    if kind == "uri":
        return URIRef(value["value"])
    if kind == "literal":
        datatype, language = value.get("datatype"), value.get("xml:lang")
        if "its:dir" in value or (language and datatype):
            return _described(value["value"], datatype, language, value.get("its:dir"))
        return Literal(value["value"], datatype=datatype, lang=language)
    if kind == "triple":
        return TripleTerm(*(_json_term(value["value"][part]) for part in _PARTS))
    return jsonresults.parseJsonTerm(value)


class _Variables(dict):
    """One object for each name: RDFLib makes one for each value."""

    def __missing__(self, name):
        self[name] = variable = Variable(name)
        return variable


class Rdf12JSONResult(Result, jsonresults.JSONResult):
    def _get_bindings(self):
        variables = _Variables()
        return [
            {variables[name]: _json_term(value) for name, value in row.items()}
            for row in self.json["results"]["bindings"]
        ]


_json = second_copy(jsonresults.JSONResultParser, JSONResult=Rdf12JSONResult)


class Rdf12JSONResultParser(_json.JSONResultParser):
    pass


def _xml_term(element):
    kind = element.tag
    if kind == _URI:
        return URIRef(element.text)
    if kind == _LITERAL:
        text = element.text or ""
        datatype, language = element.get("datatype"), element.get(_LANGUAGE)
        direction = element.get(_DIRECTION)
        if direction is not None or (language and datatype == _LANG_STRING):
            return _described(text, datatype, language, direction)
        if datatype:
            # As in RDFLib, any other datatype goes before a language.
            return Literal(text, datatype=URIRef(datatype))
        return Literal(text, lang=language)
    if kind == _TRIPLE:
        parts = {part.tag: part for part in element}
        # A comment can stand before the term too.
        return TripleTerm(*(_xml_term(_first(parts[_ELEMENT + part])) for part in _PARTS))
    return xmlresults.parseTerm(element)


def _first(element):
    return next(child for child in element if isinstance(child.tag, str))


class _CompleteText(XMLGenerator):
    def characters(self, content):
        # The original leaves out what is false, such as the literal 0.
        text = str(content)
        if "\r" not in text:
            super().characters(text)
            return
        first, *others = text.split("\r")
        super().characters(first)
        for part in others:
            # Writes its text without escaping it.
            self.ignorableWhitespace("&#13;")
            super().characters(part)


_xml = second_copy(xmlresults.XMLResultParser, parseTerm=_xml_term, XMLGenerator=_CompleteText)


class _Rdf12XMLWriter(_xml.SPARQLXMLWriter):
    def write_rdf12_binding(self, name, term):
        with self._element("binding", {(None, "name"): str(name)}):
            self._write_term(term)

    def _write_term(self, term):
        if type(term) is TripleTerm:
            with self._element("triple"):
                for part in _PARTS:
                    with self._element(part):
                        self._write_term(getattr(term, part))
            return
        attributes = {}
        if isinstance(term, Literal):
            kind = "literal"
            if term.language:
                attributes[XML_NAMESPACE, "lang"] = term.language
            elif term.datatype:
                attributes[None, "datatype"] = term.datatype
        else:
            kind = "uri" if isinstance(term, URIRef) else "bnode"
        directed = type(term) is DirectionalLiteral
        if directed:
            # The root is written before the terms are known, so each literal declares it.
            self.writer.startPrefixMapping("its", _ITS)
            attributes[_ITS, "version"] = "2.0"
            attributes[_ITS, "dir"] = term.direction.value
        with self._element(kind, attributes):
            self.writer.characters(term)
        if directed:
            self.writer.endPrefixMapping("its")

    @contextmanager
    def _element(self, name, attributes=()):
        self.writer.startElementNS((_SPARQL, name), name, dict(attributes))
        yield
        self.writer.endElementNS((_SPARQL, name), name)


class Rdf12XMLResultSerializer(xmlresults.XMLResultSerializer):
    def serialize(self, stream, encoding="utf-8", **kwargs):
        if self.result.type == "ASK":
            super().serialize(stream, encoding, **kwargs)
            return
        writer = _Rdf12XMLWriter(stream, encoding)
        writer.write_header(self.result.vars)
        writer.write_results_header()
        for row in self.result.bindings:
            writer.write_start_result()
            for name, term in row.items():
                # Comparing with a tuple of classes is slower.
                kind = type(term)
                if kind is DirectionalLiteral or kind is TripleTerm:
                    writer.write_rdf12_binding(name, term)
                else:
                    writer.write_binding(name, term)
            writer.write_end_result()
        writer.close()


class Rdf12XMLResult(Result, xmlresults.XMLResult):
    # The same steps, with the names of the second copy.
    __init__ = _xml.XMLResult.__init__


class Rdf12XMLResultParser(xmlresults.XMLResultParser):
    def parse(self, source, content_type=None):
        return Rdf12XMLResult(source)
