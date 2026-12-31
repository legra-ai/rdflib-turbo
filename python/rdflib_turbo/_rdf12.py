"""RDF 1.2 terms that RDFLib 7 cannot represent: triple terms and base directions (ADR 0086).

RDFLib 7.x has no triple term and no base direction on ``Literal``. These typed
terms extend RDFLib's own classes, so they are ``rdflib.term.Node`` instances
and work wherever RDFLib accepts a node. rdflib-turbo returns them from its
parsers, stores and SPARQL results, and accepts them on every input path.
"""

from __future__ import annotations

import json
from collections.abc import Iterator
from enum import StrEnum

from rdflib.term import BNode, Identifier, Literal, URIRef

from ._literal_text import corrected
from ._native import MAX_TRIPLE_TERM_DEPTH, TripleTermNestingError, UnrepresentableTermError

__all__ = [
    "MAX_TRIPLE_TERM_DEPTH",
    "BaseDirection",
    "DirectionalLiteral",
    "TripleTerm",
    "TripleTermNestingError",
    "UnrepresentableTermError",
]


class BaseDirection(StrEnum):
    """The RDF 1.2 initial text direction of a language-tagged string."""

    LTR = "ltr"
    RTL = "rtl"


class DirectionalLiteral(Literal):
    """An RDF 1.2 directional language-tagged string, ``"text"@ar--rtl``.

    Its datatype is ``rdf:dirLangString``; like RDFLib's language-tagged
    literals, ``datatype`` stays ``None``. Equality and hashing include the
    direction, so ``"x"@ar--rtl``, ``"x"@ar--ltr`` and ``"x"@ar`` all differ.
    RDFLib operations that build a new ``Literal`` (``+``, ``normalize``)
    return a plain ``Literal`` without the direction.
    """

    __slots__ = ("_direction",)

    _direction: BaseDirection

    def __new__(cls, lexical: str, lang: str, direction: BaseDirection | str) -> DirectionalLiteral:
        if not isinstance(lang, str) or not lang:
            raise ValueError("A directional literal requires a language tag")
        resolved = BaseDirection(direction)
        literal = super().__new__(cls, lexical, lang=lang)
        literal._direction = resolved
        return literal

    @property
    def direction(self) -> BaseDirection:
        return self._direction

    @property
    def turbo_kind(self) -> str:
        """The native term-tuple kind: ``literal-ltr`` or ``literal-rtl``."""
        return f"literal-{self._direction.value}"

    def __eq__(self, other: object) -> bool:
        if not Literal.__eq__(self, other):
            return False
        return isinstance(other, DirectionalLiteral) and other._direction is self._direction

    def __ne__(self, other: object) -> bool:
        return not self.__eq__(other)

    def __hash__(self) -> int:
        return hash((Literal.__hash__(self), self._direction.value))

    def eq(self, other: object) -> bool:
        """SPARQL term equality: the direction is part of the value."""
        return self.__eq__(other)

    def neq(self, other: object) -> bool:
        return not self.eq(other)

    def _literal_n3(self, use_plain=False, qname_callback=None) -> str:
        # RDFLib's n3() and its Turtle/TriG/N3 serializers all spell literals here.
        return f"{Literal._literal_n3(self, use_plain, qname_callback)}--{self._direction.value}"

    def __repr__(self) -> str:
        return (
            f"rdflib_turbo.DirectionalLiteral({str(self)!r}, lang={self.language!r}, "
            f"direction={self._direction.value!r})"
        )

    def __reduce__(self):
        return (DirectionalLiteral, (str(self), self.language, self._direction.value))

    def record(self) -> dict[str, str]:
        """The SPARQL 1.2 Results JSON form of this literal."""
        return {
            "type": "literal",
            "value": str(self),
            "xml:lang": str(self.language),
            "its:dir": self._direction.value,
        }


def _record(term: URIRef | BNode | Literal | TripleTerm) -> dict[str, object]:
    """The SPARQL 1.2 Results JSON form of one triple-term component."""
    if isinstance(term, TripleTerm):
        return {"type": "triple", "value": term.components_record()}
    if isinstance(term, URIRef):
        return {"type": "uri", "value": str(term)}
    if isinstance(term, BNode):
        return {"type": "bnode", "value": str(term)}
    if isinstance(term, DirectionalLiteral):
        return term.record()
    result: dict[str, object] = {"type": "literal", "value": str(term)}
    if term.language:
        result["xml:lang"] = str(term.language)
    elif term.datatype is not None:
        result["datatype"] = str(term.datatype)
    return result


class TripleTerm(Identifier):
    """An RDF 1.2 triple term ``<<( subject predicate object )>>``.

    The string value is the N-Triples 1.2 form. Two triple terms are equal
    exactly when their components are. The subject is an IRI or blank node,
    the predicate an IRI, and the object any term, including another triple
    term up to ``MAX_TRIPLE_TERM_DEPTH`` levels deep.
    """

    __slots__ = ("_depth", "_object", "_predicate", "_subject")

    _subject: URIRef | BNode
    _predicate: URIRef
    _object: URIRef | BNode | Literal | TripleTerm
    _depth: int

    def named_nodes(self) -> Iterator[BNode]:
        """Its blank nodes, twice each: a document has to name what is mentioned twice."""
        for term in (self._subject, self._object):
            if isinstance(term, BNode):
                yield from (term, term)
            elif isinstance(term, TripleTerm):
                yield from term.named_nodes()

    def __new__(
        cls,
        subject: URIRef | BNode,
        predicate: URIRef,
        object: URIRef | BNode | Literal | TripleTerm,
    ) -> TripleTerm:
        if not isinstance(subject, (URIRef, BNode)):
            raise TypeError(
                f"A triple term subject must be a URIRef or BNode, not {type(subject).__name__}"
            )
        if not isinstance(predicate, URIRef):
            raise TypeError(
                f"A triple term predicate must be a URIRef, not {type(predicate).__name__}"
            )
        if not isinstance(object, (URIRef, BNode, Literal, TripleTerm)):
            raise TypeError(f"Unsupported triple term object: {type(object).__name__}")
        depth = object._depth + 1 if isinstance(object, TripleTerm) else 1
        if depth > MAX_TRIPLE_TERM_DEPTH:
            raise TripleTermNestingError(
                f"triple term nesting depth {depth} exceeds the limit of {MAX_TRIPLE_TERM_DEPTH}"
            )
        term = super().__new__(cls, f"<<( {subject.n3()} {predicate.n3()} {object.n3()} )>>")
        term._subject = subject
        term._predicate = predicate
        term._object = object
        term._depth = depth
        return term

    def __eq__(self, other: object) -> bool:
        # The text has the tags as written; the components compare them without case.
        return isinstance(other, TripleTerm) and self._components() == other._components()

    def __ne__(self, other: object) -> bool:
        return not self.__eq__(other)

    def __hash__(self) -> int:
        return hash((TripleTerm, *self._components()))

    def _components(self) -> tuple[Identifier, Identifier, Identifier]:
        return self._subject, self._predicate, self._object

    @property
    def subject(self) -> URIRef | BNode:
        return self._subject

    @property
    def predicate(self) -> URIRef:
        return self._predicate

    @property
    def object(self) -> URIRef | BNode | Literal | TripleTerm:
        return self._object

    @property
    def depth(self) -> int:
        """The number of nested triple terms, counting this one."""
        return self._depth

    def components_record(self) -> dict[str, object]:
        """The components in the SPARQL 1.2 Results JSON form."""
        return {
            "subject": _record(self._subject),
            "predicate": _record(self._predicate),
            "object": _record(self._object),
        }

    @property
    def _turbo_json(self) -> str:
        # The native boundary reads this typed JSON (src/store/input_triple.rs).
        return json.dumps(self.components_record(), ensure_ascii=False)

    def n3(self, namespace_manager=None) -> str:
        parts = [
            part.n3(namespace_manager) for part in (self._subject, self._predicate, self._object)
        ]
        if isinstance(self._object, Literal):
            parts[2] = corrected(
                self._object, parts[2], lambda datatype: datatype.n3(namespace_manager)
            )
        return "<<( {} {} {} )>>".format(*parts)

    def toPython(self) -> TripleTerm:
        return self

    def __repr__(self) -> str:
        return f"rdflib_turbo.TripleTerm({self._subject!r}, {self._predicate!r}, {self._object!r})"

    def __reduce__(self):
        return (TripleTerm, (self._subject, self._predicate, self._object))
