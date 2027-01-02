"""Graph-scoped serialization: native N-Triples, and RDFLib for everything else."""

from rdflib import plugin
from rdflib.plugins.serializers.nt import NT11Serializer, NTSerializer
from rdflib.serializer import Serializer

from . import _jsonld, _rdf12_output, _rdfxml, _turtle
from ._loading import plugin_class
from ._reads import encode_graph

_PERMITTED = {
    **_rdf12_output.PERMITTED,
    **_turtle.PERMITTED,
    **_rdfxml.PERMITTED,
    **_jsonld.PERMITTED,
}


def permitted_writer(graph, destination, format):
    """The plugin name of our variant, if RDFLib's own serializer has `format`.

    With it, what the check before writing found, as an option for the serializer.
    """
    try:
        permitted = _PERMITTED.get(plugin_class(format, Serializer))
    except plugin.PluginException:
        # RDFLib reports the unknown format itself.
        return format, {}
    if permitted is None:
        return format, {}
    check = getattr(plugin_class(permitted, Serializer), "check", None)
    if check is not None and destination is not None:
        # RDFLib opens the destination before it looks at the names and terms.
        return permitted, check(graph) or {}
    return permitted, {}


def permitted_format(graph, destination, format):
    """Only the plugin name: pyshacl-turbo 0.10.58 and older write their reports with it."""
    return permitted_writer(graph, destination, format)[0]


class GraphSerialization:
    def serialize(self, destination=None, format="turtle", base=None, encoding=None, **args):
        # Import after graph construction to keep its facade/mixin dependency acyclic.
        from ._formulas import holds_formulas
        from .graph import Graph

        if (
            type(self) is Graph
            and not holds_formulas(self)
            and destination is None
            and format in ("nt", "nt11", "ntriples")
            and base is None
            and self.base is None
            and encoding in (None, "utf-8")
            and not args
            and plugin_class(format, Serializer) in (NTSerializer, NT11Serializer)
        ):
            return self.store.backend._native._dump_graph_nt(
                encode_graph(self.store, self), as_bytes=encoding is not None
            )
        format, found = permitted_writer(self, destination, format)
        return super().serialize(destination, format, base, encoding, **found, **args)


class DatasetSerialization:
    def serialize(self, destination=None, format="trig", base=None, encoding=None, **args):
        format, found = permitted_writer(self, destination, format)
        return super().serialize(destination, format, base, encoding, **found, **args)
