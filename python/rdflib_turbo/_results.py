"""Query results that keep RDF 1.2 terms in JSON and XML, and all text in CSV and TSV.

RDFLib's own results stay as they are.
"""

import io
from contextlib import contextmanager

from rdflib import plugin
from rdflib.query import Result as RDFLibResult
from rdflib.query import ResultParser, ResultSerializer

from ._loading import load, plugin_class

_FORMATS = "rdflib_turbo._result_formats"
# Our readers and writers have names of their own, so RDFLib uses them only for our results.
_OURS = {
    (f"rdflib.plugins.sparql.results.{name.lower()}results", f"{name}{kind.__name__}"): (
        f"rdflib-turbo:Rdf12{name}{kind.__name__}"
    )
    for name in ("JSON", "XML")
    for kind in (ResultParser, ResultSerializer)
}
for (_, _original), _name in _OURS.items():
    _kind = ResultParser if _original.endswith("Parser") else ResultSerializer
    plugin.register(_name, _kind, _FORMATS, f"Rdf12{_original}")


_IN_LINES = {
    ("rdflib.plugins.sparql.results.csvresults", "CSVResultParser"),
    ("rdflib.plugins.sparql.results.tsvresults", "TSVResultParser"),
}


@contextmanager
def _lines(source, format):
    """The source of RDFLib's readers of CSV and TSV as text that only line breaks split.

    RDFLib decodes bytes with a reader that also ends a line at U+2028, U+0085, a form feed and
    others. A value with one of these became two rows, or the document couldn't be read.
    """
    try:
        registered = plugin_class(format, ResultParser)
    except plugin.PluginException:
        registered = None
    ours = registered and (registered.__module__, registered.__name__) in _IN_LINES
    if not ours or not isinstance(source.read(0), bytes):
        yield source
    elif isinstance(source, io.BufferedIOBase):
        text = io.TextIOWrapper(source, encoding="utf-8", newline="")
        try:
            yield text
        finally:
            text.detach()  # The caller closes the source.
    else:
        yield io.StringIO(source.read().decode("utf-8"), newline="")


def _our_format(format, kind):
    """The plugin name of our variant, if RDFLib's own class has `format`."""
    try:
        registered = plugin_class(format, kind)
    except plugin.PluginException:
        # RDFLib reports the unknown format itself.
        return format
    ours = _OURS.get((registered.__module__, registered.__name__))
    if ours:
        # RDFLib loads it a moment later.
        load(_FORMATS)
    return ours or format


class Result(RDFLibResult):
    """RDFLib's ``Result``, whose JSON and XML have base directions and triple terms."""

    @staticmethod
    def parse(source=None, format=None, content_type=None, **kwargs):
        name = format or (content_type.split(";", 1)[0] if content_type else "xml")
        with _lines(source, name) as source:
            found = RDFLibResult.parse(
                source, _our_format(name, ResultParser), content_type, **kwargs
            )
        if type(found) is RDFLibResult:
            # RDFLib's readers of the other formats make its own class.
            result = Result(found.type)
            vars(result).update(vars(found))
            return result
        return found

    def serialize(self, destination=None, encoding="utf-8", format="xml", **args):
        if self.type not in ("CONSTRUCT", "DESCRIBE"):
            format = _our_format(format, ResultSerializer)
        return super().serialize(destination, encoding, format, **args)
