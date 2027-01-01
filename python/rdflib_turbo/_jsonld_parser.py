"""RDFLib's JSON-LD parser, with what it loses without a message.

It reads the documents that name a context by its address, because it loads those, and
those with options that the native reader doesn't have. It leaves out base directions and
values with a wrong language, and reads ``rdf:langString`` without a language as a datatype.
Here the result, the errors and the warnings are those of the native reader. The contexts
are still loaded by RDFLib. Everything else is RDFLib's installed code: only `_to_object` is
extended.
"""

import json
from collections import Counter
from contextvars import ContextVar

from rdflib import RDF
from rdflib.parser import Parser
from rdflib.plugins.parsers.jsonld import JsonLDParser
from rdflib.plugins.shared.jsonld.context import UNDEF
from rdflib.plugins.shared.jsonld.keys import NONE
from rdflib.term import Literal, URIRef

from ._jsonld_context import DirectedContext
from ._loading import plugin_class
from ._parsers import batched
from ._rdf12 import BaseDirection, DirectionalLiteral
from ._rdf12_output import second_copy

_NEED_LANGUAGE = {RDF.langString, URIRef(f"{RDF}dirLangString")}
_NO_LANGUAGE = "direction", "its value has no language"
_WRONG_LANGUAGE = "language", "it is no language tag, and its value is left out"
_REPEATED = "member", "its object has it again, and the last counts"
# The errors of the native reader.
_INVALID = "JSON-LD processing failed: invalid"
# As many of one sort as the native reader names for a document.
_SHOWN = 5

_copy = second_copy(JsonLDParser, Context=DirectedContext)


class Ignored:
    """What a document has that is ignored, for the log."""

    def __init__(self):
        self._total = Counter()
        # bounded: _SHOWN messages of each of three sorts.
        self._messages = {}

    def add(self, sort, text):
        self._total[sort] += 1
        messages = self._messages.setdefault(sort, [])
        if len(messages) < _SHOWN:
            kind, reason = sort
            messages.append(f'JSON-LD {kind} "{text}" is ignored: {reason}')

    def look_at_members(self, document):
        """Find what an object has more than once, which JSON readers don't tell."""

        def look(pairs):
            members = dict(pairs)
            if len(members) < len(pairs):
                for name, count in Counter(name for name, _ in pairs).items():
                    for _ in range(count - 1):
                        self.add(_REPEATED, name)
            return members

        json.loads(document, object_pairs_hook=look)

    def messages(self):
        found = []
        for sort, messages in self._messages.items():
            found += messages
            more = self._total[sort] - len(messages)
            if more:
                found.append(f"{more} more JSON-LD {sort[0]}s are ignored")
        return found


# RDFLib's parser makes the object that reads the document itself.
_current = ContextVar("the ignored parts of the document that is being read")


class _CompleteParser(_copy.Parser):
    def __init__(self, *arguments, **options):
        super().__init__(*arguments, **options)
        self._ignored = _current.get()

    def _to_object(self, dataset, graph, context, term, node, inlist=False):
        if term and term.type == NONE:
            # RDFLib gives the string no language then. The term has no type for its values, so
            # they get the default language and direction. Its own don't count: JSON-LD ignores
            # them in every term that has "@type".
            term = term._replace(type=None, language=UNDEF, name=None)
        found = super()._to_object(dataset, graph, context, term, node, inlist)
        if found is None:
            language = _language(context, node)
            if isinstance(language, str) and " " in language:
                self._ignored.add(_WRONG_LANGUAGE, language)
        elif isinstance(found, Literal):
            if not found.language and found.datatype in _NEED_LANGUAGE:
                raise ValueError(
                    f'the value "{found}" has the datatype rdf:langString or '
                    "rdf:dirLangString, which needs a language tag"
                )
            direction = _direction(context, term, node)
            if direction is not None and (found.datatype is None or isinstance(node, dict)):
                if found.language:
                    return DirectionalLiteral(found, found.language, direction)
                self._ignored.add(_NO_LANGUAGE, direction)
        return found


def _language(context, node):
    if isinstance(node, tuple):
        return None if node[0] is None else node[1]
    if isinstance(node, dict) and context.get_value(node) is not None:
        return context.get_language(node)
    return None


def _direction(context, term, node):
    if isinstance(node, dict):
        if context.direction_names.isdisjoint(node):
            return None
        # A value object has only the direction that it names.
        [name, *_] = context.direction_names.intersection(node)
        if context.get_type(node) is not None:
            raise ValueError(f"{_INVALID} value object: @type with @language or @direction")
        return _base_direction(node[name], name)
    text = node[0] if isinstance(node, tuple) else node
    direction = context.direction_of(term and term.name) if isinstance(text, str) else None
    return None if direction is None else _base_direction(direction, direction)


def _base_direction(direction, place):
    try:
        return BaseDirection(direction)
    except ValueError:
        raise ValueError(f"{_INVALID} base direction: {place}") from None


_copy.Parser = _CompleteParser


class CompleteJsonLDParser(_copy.JsonLDParser):
    def __init__(self):
        super().__init__()
        self.ignored = Ignored()

    def parse(self, *arguments, **options):
        token = _current.set(self.ignored)
        try:
            super().parse(*arguments, **options)
        finally:
            _current.reset(token)


def parse_json_ld(source, sink, options, document=None):
    """Read with this parser, unless you registered your own, and tell what is ignored.

    `document` is the text of the source, if it is known.
    """
    registered = plugin_class("json-ld", Parser)
    own = registered is JsonLDParser
    parser = CompleteJsonLDParser() if own else registered()
    with batched(sink.store):
        parser.parse(source, sink, **options)
    if not own:
        return []
    if document is not None:
        parser.ignored.look_at_members(document)
    return parser.ignored.messages()
