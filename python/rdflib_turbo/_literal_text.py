"""Literals as text that is read back as the same literal."""

import re

from rdflib import XSD

# The short forms of https://www.w3.org/TR/turtle/#literals that RDFLib can write.
_INTEGER = re.compile(r"[+-]?[0-9]+")
_DECIMAL = re.compile(r"[+-]?[0-9]*\.[0-9]+")
_DOUBLE = re.compile(r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?")


# The datatypes of literals that RDFLib does not always write as they are.
_REWRITTEN = {XSD.boolean, XSD.integer, XSD.decimal, XSD.double, XSD.float}
# RDFLib writes the name of XSD for the text of these Python values.
PYTHON_NAMES = {"inf": "INF", "-inf": "-INF", "nan": "NaN", "Infinity": "INF", "-Infinity": "-INF"}


def keeps_meaning(literal, written):
    """Whether Turtle reads `written`, RDFLib's text for it, as `literal`.

    RDFLib rewrites a decimal such as ``1`` to ``1.0``, every double to the form
    with an exponent, and Python's ``inf``. That stays, if the number is the same.
    """
    if literal.datatype not in _REWRITTEN:
        return True
    text = str(literal)
    if written.startswith('"'):
        return text in PYTHON_NAMES or written.startswith(literal._quote_encode())
    if literal.datatype == XSD.integer:
        return _INTEGER.fullmatch(text) is not None
    if literal.datatype == XSD.boolean:
        return text in ("true", "false")
    if literal.datatype == XSD.decimal:
        return _DECIMAL.fullmatch(written) is not None
    return _DOUBLE.fullmatch(text) is not None and float(written) == float(text)


def _quoted(literal):
    text = literal._quote_encode()
    if "\n" in literal and literal.endswith('\\"'):
        # RDFLib takes the backslash before the last quote for its escape.
        return text[:-4] + '\\""""'
    return text


def corrected(literal, written, name):
    """`written`, RDFLib's text for the literal, or other text if that means something else.

    `name` writes the IRI of a datatype.
    """
    if not keeps_meaning(literal, written):
        return f"{_quoted(literal)}^^{name(literal.datatype)}"
    if "\n" in literal and written.startswith('"'):
        return _quoted(literal) + written[len(literal._quote_encode()) :]
    return written
