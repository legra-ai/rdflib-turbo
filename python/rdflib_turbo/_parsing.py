"""Explicit JSON-LD option dispatch over the caller's native transaction sink."""

import codecs
import json
import re
from inspect import getattr_static
from io import BytesIO
from pathlib import Path
from urllib.parse import urldefrag, urljoin, urlsplit

from rdflib.parser import InputSource, PythonInputSource, StringInputSource

from ._loading import load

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

# bounded: the native names of RDF/XML and its media type.
XML_FORMATS = frozenset({"xml", "rdfxml", "application/rdf+xml"})
# bounded: RDFLib's name of TriX, which is XML too, and its media type.
TRIX_FORMATS = frozenset({"trix", "application/trix"})

# bounded: the formats in which every IRI is absolute.
_WITHOUT_RELATIVE_NAMES = frozenset({"nt", "nquads"})

# In longer documents this search takes more time than asking for the folder.
_SHORT = 4096
_RELATIVE_IN_TURTLE = re.compile(r"<(?![A-Za-z][A-Za-z0-9+.\-]*:)")
# Each string is a keyword, a blank node or an absolute IRI, or belongs to a literal.
_ABSOLUTE_JSON_LD = re.compile(
    r"""[^"]*+(?:"(?:
        @(?:value|language|direction)"\s*+:\s*+"
        |@(?=(?:id|type|graph|list|set|value|language|direction|context)")
        |_:
        |[A-Za-z][A-Za-z0-9+.\-]*+:
    )(?:[^"\\]|\\.)*+"[^"]*+)*+""",
    re.DOTALL | re.VERBOSE,
)

_DECLARED_ENCODING = re.compile(
    rb"""(?:\xef\xbb\xbf)?<\?xml[^>]*\sencoding\s*=\s*["']([\w.-]+)["']"""
)


def _declares_utf_8(document: bytes) -> bool:
    """Whether an XML document names UTF-8, in any spelling that Python knows.

    RDFLib's own parser refuses a file that calls it "utf8", but not such bytes.
    """
    declared = _DECLARED_ENCODING.match(document)
    if declared is None:
        return False
    try:
        return codecs.lookup(declared[1].decode("ascii")).name in {"utf-8", "utf-8-sig"}
    except LookupError:
        return False


def given_bytes(source, data):
    """The document that a caller of ``parse`` gave as bytes, or ``None``.

    RDFLib takes these for UTF-8, whatever an RDF/XML document declares. Here
    such a document is read as a file with the same bytes.
    """
    document = source if data is None else data
    return bytes(document) if isinstance(document, (bytes, bytearray)) else None


def as_file(source, data):
    """The two arguments of ``parse``, with bytes of XML that RDFLib has to read as a file.

    These are the ones that do not declare UTF-8, for which RDFLib takes them.
    """
    document = given_bytes(source, data)
    if document is None or _declares_utf_8(document) or (source is not None and data is not None):
        return source, data
    return BytesIO(document), None


def bytes_encoding(source: InputSource) -> str:
    """The encoding of the bytes of a JSON-LD source: UTF-8 unless its caller set another.

    RDFLib takes a given document for UTF-8, also when an ``InputSource`` holds it.
    """
    given = None if isinstance(source, StringInputSource) else source.getEncoding()
    return given or "utf-8"


def _has_only_absolute_names(document: str, native_format: str) -> bool:
    """Whether a document has no relative name. ``False`` if that is not certain."""
    if native_format == "json-ld":
        return _ABSOLUTE_JSON_LD.fullmatch(document) is not None
    # In N3, ":a" is a relative name if the document doesn't declare the prefix.
    return native_format != "n3" and _RELATIVE_IN_TURTLE.search(document) is None


def document_base(
    source: InputSource, native_format: str, document: str | bytes, own_base: str | None
) -> str | None:
    """The IRI against which the names in a document are resolved, before its own ``@base``.

    As in RDFLib: the public ID, else the place of the document, else the current
    folder. RDFLib doesn't resolve names in RDF/XML against the folder, but keeps them
    as they are, which the store cannot do. There the base of the graph is the last
    choice; for other formats it is for writing only.
    """
    if native_format in _WITHOUT_RELATIVE_NAMES:
        return None
    given = source.getPublicId()
    name = given or source.getSystemId()
    # A pipe has a number instead of a name.
    if not isinstance(name, str):
        name = ""
    if native_format == "xml":
        if given:
            # A relative public ID leaves relative names without a base, which is an error.
            return name if urlsplit(name).scheme else None
        if _is_absolute(name):
            return name
        return own_base if own_base and _is_absolute(own_base) else None
    # A full IRI doesn't need the folder, which takes longer than reading a short document.
    if _is_absolute(name) and not re.match("file:(?!/)", name, re.IGNORECASE):
        return urldefrag(urljoin("file:///", name))[0]
    if len(document) <= _SHORT and _has_only_absolute_names(document, native_format):
        return None
    try:
        if name and not given and not _is_absolute(name):
            # The path of an open file, which RDFLib takes for an IRI: a space stays one.
            return Path(name).absolute().as_uri()
        return urldefrag(urljoin(f"{Path.cwd().as_uri()}/", name))[0]
    except FileNotFoundError:
        # The folder is gone. A document without relative names can still be read. The
        # parser refuses such a name, but in JSON-LD it drops the statement.
        if native_format == "json-ld" and not _has_only_absolute_names(document, native_format):
            raise
        return None


def _is_absolute(place: str) -> bool:
    # One letter is the drive of a Windows path. A public ID is no path.
    return len(urlsplit(place).scheme) > 1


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
    def __init__(self, native_format, options):
        self.base = None
        self.is_jsonld = native_format == "json-ld"
        self.is_xml = native_format == "xml"
        self.format = native_format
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
        self.base = options.get("base")
        # The native parser already implements the default 1.1 mode and base IRI.
        if version == 1.1 and options.keys() <= {"version", "base"}:
            return
        self.plugin_options = options

    def parse_plugin(self, source, sink):
        options = self.plugin_options
        if options is None:
            if not self.is_jsonld or not (
                isinstance(source, PythonInputSource) or _context_metadata(source)
            ):
                return None
            options = self.requested_options
        # Selected option capability, never a retry after a native parser error.
        load("rdflib_turbo._jsonld_parser")
        from ._jsonld_parser import parse_json_ld

        return parse_json_ld(source, sink, options)

    def parse_remote_contexts(self, document, source, sink):
        """Parse a read document through RDFLib's JSON-LD plugin when it loads contexts.

        Selected from the document itself before native parsing, never as a retry.
        Like ``parse_plugin``, return what the document has that is ignored, or
        ``None`` if the native parser is the one to read it.
        """
        if not self.is_jsonld or not references_remote_context(document):
            return None
        selected = StringInputSource(document.encode("utf-8"), system_id=source.getSystemId())
        selected.setPublicId(source.getPublicId())
        load("rdflib_turbo._jsonld_parser")
        from ._jsonld_parser import parse_json_ld

        return parse_json_ld(selected, sink, self.requested_options or {}, document)
