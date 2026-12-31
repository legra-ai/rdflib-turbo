"""What RDFLib's serializers leave out of RDF 1.2, without a message (ADR 0086).

Turtle, TriG and N3 spell every term with its ``n3()``, so they are complete. The line
formats get the text of RDF 1.2 here. HexTuples and TriX have no form for a base direction
or a triple term, and raise ``UnrepresentableTermError`` before anything is written.
Everything else is unchanged.
"""

from importlib.util import find_spec, module_from_spec

from rdflib import plugin
from rdflib.plugins.serializers import hext, nquads, nt, patch
from rdflib.plugins.serializers.hext import HextuplesSerializer
from rdflib.plugins.serializers.trix import TriXSerializer
from rdflib.serializer import Serializer
from rdflib.term import BNode, Literal, URIRef

from ._rdf12 import DirectionalLiteral, TripleTerm, UnrepresentableTermError

RDF12_TERMS = (DirectionalLiteral, TripleTerm)


def second_copy(serializer, **changes):
    """The installed module of one of RDFLib's classes, loaded once more and changed.

    So RDFLib's own module stays as it is, and there is no copy of its code to keep up to date.
    """
    spec = find_spec(serializer.__module__)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    vars(module).update(changes)
    return module


def refuse(name, term):
    raise UnrepresentableTermError(
        f"{name} has no form for the RDF 1.2 term {term}. "
        "Use Turtle, TriG, N-Triples or N-Quads, such as format='trig'"
    )


def line_term(term):
    """The text of an object in N-Triples 1.2."""
    if isinstance(term, TripleTerm):
        parts = map(line_term, (term.subject, term.predicate, term.object))
        return "<<( {} {} {} )>>".format(*parts)
    return _object(term)


def first_terms(graph, whole=True):
    """The first literal with a direction and the first triple term, or ``None`` for each.

    RDF/XML has only the default graph of a dataset, unless that is the union: not `whole`.
    """
    from ._formulas import holds_formulas

    dataset = hasattr(graph, "default_graph")
    everything = dataset and (whole or graph.default_union)
    # Our writers are registered with RDFLib, so they can get a graph of RDFLib too.
    if not hasattr(graph.store, "backend") or holds_formulas(graph):
        rows = graph.quads() if everything else graph.triples((None, None, None))
        found = dict.fromkeys(RDF12_TERMS)
        for row in rows:
            if type(row[2]) in found:
                found[type(row[2])] = line_term(row[2])
        return tuple(found.values())
    store = graph.store
    scope = None if everything else store._graph(graph.default_graph if dataset else graph)
    return store.backend._native.rdf12_terms(scope)


def _object(term):
    """The text of an object for a row. A call more costs a few percent of the time."""
    if isinstance(term, Literal):
        text = nt._quote_encode(term)
        if term.language:
            text = f"{text}@{term.language}"
            # Only a literal with a language can have a direction.
            return f"{text}--{term.direction.value}" if type(term) is DirectionalLiteral else text
        return f"{text}^^<{term.datatype}>" if term.datatype else text
    return line_term(term) if type(term) is TripleTerm else term.n3()


def _nt_row(triple):
    return f"{triple[0].n3()} {triple[1].n3()} {_object(triple[2])} .\n"


def _nq_row(triple, context):
    name = context.n3() if context and context != nquads.DATASET_DEFAULT_GRAPH_ID else ""
    return f"{triple[0].n3()} {triple[1].n3()} {_object(triple[2])} {name} .\n"


_nt = second_copy(nt.NTSerializer, _nt_row=_nt_row)
_nquads = second_copy(nquads.NQuadsSerializer, _nq_row=_nq_row)
_patch = second_copy(patch.PatchSerializer, _nt_row=_nt_row, _nq_row=_nq_row)


class Rdf12NTSerializer(_nt.NTSerializer):
    pass


class Rdf12NQuadsSerializer(_nquads.NQuadsSerializer):
    pass


class Rdf12PatchSerializer(_patch.PatchSerializer):
    pass


class _Refusing:
    @classmethod
    def check(cls, graph):
        for term in filter(None, first_terms(graph)):
            refuse(cls.format_name, term)


class RefusingHextuplesSerializer(_Refusing, HextuplesSerializer):
    format_name = "HexTuples"

    def __new__(cls, store):
        # RDFLib's method sets the attributes of its class, and calls itself for another one.
        HextuplesSerializer.__new__(HextuplesSerializer, store)
        return object.__new__(cls)

    def _hex_line(self, triple, context_str):
        """As RDFLib's method, in one with the check: a call for each statement costs 1%."""
        subject, predicate, term = triple
        if not isinstance(subject, (URIRef, BNode)):
            return None
        language = self.empty
        if isinstance(term, Literal):
            if type(term) is DirectionalLiteral:
                refuse(self.format_name, line_term(term))
            value = term
            datatype = self.xsd_string
            if term.language is not None:
                language = f"{term.language}"
                datatype = self.lang_str
            if term.datatype is not None:
                datatype = f"{term.datatype}"
        elif isinstance(term, URIRef):
            value, datatype = f"{term}", self.str_global_id
        elif isinstance(term, BNode):
            value, datatype = term.n3(), self.str_local_id
        elif isinstance(term, TripleTerm):
            refuse(self.format_name, line_term(term))
        else:
            return None
        name = f"{subject}" if isinstance(subject, URIRef) else subject.n3()
        line = [name, predicate, value, datatype, language, context_str]
        if hext._HAS_ORJSON:
            return hext.orjson.dumps(line, option=hext.orjson.OPT_APPEND_NEWLINE)
        return hext.json.dumps(line) + "\n"


class RefusingTriXSerializer(_Refusing, TriXSerializer):
    format_name = "TriX"

    def _writeTriple(self, triple):
        if type(triple[2]) in RDF12_TERMS:
            refuse(self.format_name, line_term(triple[2]))
        super()._writeTriple(triple)


PERMITTED = {
    nt.NTSerializer: "rdflib-turbo:Rdf12NTSerializer",
    nt.NT11Serializer: "rdflib-turbo:Rdf12NTSerializer",
    nquads.NQuadsSerializer: "rdflib-turbo:Rdf12NQuadsSerializer",
    patch.PatchSerializer: "rdflib-turbo:Rdf12PatchSerializer",
    HextuplesSerializer: "rdflib-turbo:RefusingHextuplesSerializer",
    TriXSerializer: "rdflib-turbo:RefusingTriXSerializer",
}
for _name in set(PERMITTED.values()):
    plugin.register(_name, Serializer, __name__, _name.partition(":")[2])
