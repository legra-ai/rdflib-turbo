"""pySHACL ontology inoculation requests for borrowed native validation.

pySHACL 0.40.2 copies an ontology's RDFS and OWL axioms and its explicit
NamedIndividuals into the data graph before inference and validation, and binds
every ontology prefix the data graph does not already bind. Native validation
stages that copy privately on the store or transaction it borrows (ADR 0079);
the copy and the bindings reach the caller's graph only for in-place validation.
"""

from rdflib import URIRef

from . import _native


class OntologyInoculation:
    """A parsed ontology and its prefixes, reusable across native validations."""

    __slots__ = ("_namespaces", "_native")

    def __init__(self, source, namespaces=()):
        """Parse a flattened N-Triples ontology document once."""
        if not isinstance(source, str):
            raise TypeError("An ontology inoculation source must be an N-Triples string")
        self._native = _native.Inoculation(source)
        self._namespaces = tuple(
            (str(prefix), URIRef(namespace)) for prefix, namespace in namespaces
        )

    def missing(self, bound):
        """Ontology bindings whose prefix `bound` lacks, in ontology order."""
        prefixes = {prefix for prefix, _ in bound}
        return tuple(
            (prefix, namespace) for prefix, namespace in self._namespaces if prefix not in prefixes
        )

    def merged(self, namespaces):
        """A private copy of `namespaces` with pySHACL's ontology bindings applied."""
        merged = namespaces.copy()
        for prefix, namespace in self.missing(namespaces.items()):
            merged.bind(prefix, namespace)
        return merged


def _native_ontology(ontology):
    if ontology is None:
        return None
    if not isinstance(ontology, OntologyInoculation):
        raise TypeError("ontology must be an OntologyInoculation")
    return ontology._native


def _staged(ontology):
    """Positional ontology arguments: none, so owners without inoculation keep their arity."""
    return () if ontology is None else (ontology,)


def _rule_preparation(ontology):
    """Rule preparation keywords: rules without an ontology keep the base protocol call."""
    return {} if ontology is None else {"ontology": _native_ontology(ontology)}
