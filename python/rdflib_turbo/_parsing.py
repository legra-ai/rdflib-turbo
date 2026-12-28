"""Explicit JSON-LD option dispatch over the caller's native transaction sink."""

import json
import re
from inspect import getattr_static

from rdflib import plugin
from rdflib.parser import Parser, StringInputSource

# bounded: the seven named options in RDFLib's JSON-LD parser contract.
JSONLD_OPTIONS = frozenset(
    {
        "version",
        "context",
        "base",
        "skolemize",
        "encoding",
        "generalized_rdf",
        "extract_all_scripts",
    }
)
# bounded: the native alias and the two RDFLib JSON-LD format names.
JSONLD_FORMATS = frozenset({"json-ld", "jsonld", "application/ld+json"})

# bounded: the native names of RDF/XML and its media type.
XML_FORMATS = frozenset({"xml", "rdfxml", "application/rdf+xml"})

# RDFLib's own parser refuses a file that calls UTF-8 "utf8", but not such bytes.
_UTF_8_DECLARED = re.compile(
    rb"""(?:\xef\xbb\xbf)?<\?xml[^>]*\sencoding\s*=\s*["']utf[-_]?8["']""", re.IGNORECASE
)


def given_bytes(source, data):
    """The document that a caller of ``parse`` gave as bytes, or ``None``.

    RDFLib takes these for UTF-8, whatever an RDF/XML document declares. Here
    such a document is read as a file with the same bytes.
    """
    document = source if data is None else data
    return bytes(document) if isinstance(document, (bytes, bytearray)) else None


def bytes_for_rdflib(source, data):
    """The RDF/XML bytes that RDFLib's own parser has to read as a file.

    These are the ones that do not declare UTF-8, for which RDFLib takes them.
    """
    document = given_bytes(source, data)
    return None if document is None or _UTF_8_DECLARED.match(document) else document


def _context_metadata(source):
    # Inspect capability without evaluating descriptors or consuming link iterators.
    try:
        getattr_static(source, "url")
        getattr_static(source, "links")
    except AttributeError:
        return getattr_static(type(source), "__getattr__", None) is not None
    return True


# A `"@context"` key with a string or list value, or an `"@import"` key. Keys
# spelled with JSON escapes are decoded by the full walk below.
_REMOTE_CONTEXT_SYNTAX = re.compile(r'"@(?:context"\s*:\s*["\[]|import")')


def _names_remote_context(value):
    """A `@context` value that refers to a document instead of defining terms."""
    if isinstance(value, str):
        return True
    if isinstance(value, list):
        return any(isinstance(item, str) for item in value)
    return isinstance(value, dict) and isinstance(value.get("@import"), str)


def references_remote_context(document):
    """Whether a JSON-LD document loads any context, including a scoped one, by IRI.

    The native parser has no document loader. RDFLib's parser fetches such
    contexts, so these documents are parsed by RDFLib's JSON-LD plugin.
    """
    if "\\u" not in document and _REMOTE_CONTEXT_SYNTAX.search(document) is None:
        # Every IRI reference is a string `@context` value, a list or `@import`.
        return False
    try:
        pending = [json.loads(document)]
    except ValueError:
        # Not JSON: the native parser reports the syntax error.
        return False
    while pending:
        node = pending.pop()
        if isinstance(node, dict):
            if _names_remote_context(node.get("@context")):
                return True
            pending.extend(node.values())
        elif isinstance(node, list):
            pending.extend(node)
    return False


class JsonLdOptions:
    def __init__(self, rdf_format, options, base):
        self.base = base
        self.is_jsonld = rdf_format in JSONLD_FORMATS
        self.is_xml = rdf_format in XML_FORMATS
        self.format = "json-ld" if self.is_jsonld else "xml" if self.is_xml else rdf_format
        self.plugin_format = "json-ld" if rdf_format == "jsonld" else rdf_format
        self.requested_options = options
        self.plugin_options = None
        if not options:
            return
        if not self.is_jsonld:
            raise TypeError(f"Unsupported native parser options: {sorted(options)}")
        unknown = options.keys() - JSONLD_OPTIONS
        if unknown:
            raise TypeError(f"Unsupported JSON-LD parser options: {sorted(unknown)}")
        if options.get("generalized_rdf"):
            raise NotImplementedError("Generalized RDF predicates are unsupported")
        version = float(options.get("version", 1.1))
        if version not in {1.0, 1.1}:
            raise NotImplementedError(f"Unsupported JSON-LD version: {version}")
        self.format = "json-ld"
        self.base = options.get("base") or base
        # The native parser already implements the default 1.1 mode and base IRI.
        if version == 1.1 and options.keys() <= {"version", "base"}:
            return
        self.plugin_options = options

    def parse_plugin(self, source, sink):
        options = self.plugin_options
        if options is None:
            if not self.is_jsonld or not _context_metadata(source):
                return False
            options = self.requested_options
        # Selected option capability, never a retry after a native parser error.
        plugin.get(self.plugin_format, Parser)().parse(source, sink, **options)
        return True

    def parse_remote_contexts(self, document, source, sink):
        """Parse a read document through RDFLib's JSON-LD plugin when it loads contexts.

        Selected from the document itself before native parsing, never as a retry.
        """
        if not self.is_jsonld or not references_remote_context(document):
            return False
        selected = StringInputSource(document.encode("utf-8"), system_id=source.getSystemId())
        selected.setPublicId(source.getPublicId())
        plugin.get("json-ld", Parser)().parse(selected, sink, **(self.requested_options or {}))
        return True
