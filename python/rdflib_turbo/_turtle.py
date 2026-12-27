"""RDFLib's Turtle serializers, without the names that Turtle's grammar forbids.

RDFLib abbreviates an IRI whenever its own rules split it, and declares any
prefix that is bound. Turtle does not allow a few letters, such as ``µ`` and
``ª``, or prefixes such as ``1``. RDFLib can also split an IRI inside a percent
escape, and declare a namespace that is no IRI. Other readers refuse such a
document, so these terms are full IRIs here. Everything else is unchanged.
"""

import re

from rdflib import plugin
from rdflib.plugins.serializers.longturtle import LongTurtleSerializer
from rdflib.plugins.serializers.n3 import N3Serializer
from rdflib.plugins.serializers.trig import TrigSerializer
from rdflib.plugins.serializers.turtle import TurtleSerializer
from rdflib.serializer import Serializer

_START = (
    "A-Za-z\u00c0-\u00d6\u00d8-\u00f6\u00f8-\u02ff\u0370-\u037d\u037f-\u1fff\u200c\u200d"
    "\u2070-\u218f\u2c00-\u2fef\u3001-\ud7ff\uf900-\ufdcf\ufdf0-\ufffd\U00010000-\U000effff"
)
_FURTHER = _START + "0-9_\u00b7\u0300-\u036f\u203f\u2040\\-"
_ESCAPED = r"%[0-9A-Fa-f]{2}|\\[_~.\-!$&'()*+,;=/?#@%]"
# PNAME_NS and PNAME_LN of https://www.w3.org/TR/turtle/#sec-grammar-grammar
# Possessive repeats keep no state for each letter of a very long name.
_PREFIXED_NAME = re.compile(
    rf"(?:[{_START}][{_FURTHER}.]*+(?<!\.))?:"
    rf"(?:(?:[{_START}_:0-9]|{_ESCAPED})(?:[{_FURTHER}.:]++|{_ESCAPED})*+(?<!(?<!\\)\.))?"
)
_PARTIAL_ESCAPE = re.compile(r"%[0-9A-Fa-f]?$")


class _PermittedNames:
    def reset(self):
        super().reset()
        # The names written so far. RDFLib keeps every IRI of the graph as well.
        self._permitted = {}

    def get_pname(self, uri, gen_prefix=True):
        name = self._permitted.get(uri)
        if name is not None:
            return name
        declared = len(self.namespaces)
        name = super().get_pname(uri, gen_prefix)
        if name is None:
            return None
        if _PREFIXED_NAME.fullmatch(name) and not _PARTIAL_ESCAPE.search(
            self.namespaces[name.partition(":")[0]]
        ):
            self._permitted[uri] = name
            return name
        if len(self.namespaces) > declared:
            # Declared for this name only, and possibly not a permitted prefix.
            self.namespaces.popitem()
        return None


class PermittedTurtleSerializer(_PermittedNames, TurtleSerializer):
    pass


class PermittedLongTurtleSerializer(_PermittedNames, LongTurtleSerializer):
    pass


class PermittedTrigSerializer(_PermittedNames, TrigSerializer):
    pass


class PermittedN3Serializer(_PermittedNames, N3Serializer):
    pass


_PERMITTED = {
    permitted.__mro__[2]: f"rdflib-turbo:{permitted.__name__}"
    for permitted in (
        PermittedTurtleSerializer,
        PermittedLongTurtleSerializer,
        PermittedTrigSerializer,
        PermittedN3Serializer,
    )
}
for _name in _PERMITTED.values():
    plugin.register(_name, Serializer, __name__, _name.partition(":")[2])


def permitted_format(format):
    """The plugin name of our variant, if RDFLib's own serializer has `format`."""
    try:
        return _PERMITTED.get(plugin.get(format, Serializer), format)
    except plugin.PluginException:
        # RDFLib reports the unknown format itself.
        return format
