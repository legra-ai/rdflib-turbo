"""RDFLib's JSON-LD context, which also knows ``@direction``.

RDFLib reads a context without its directions, so it leaves them out of what it reads and
writes. Everything else, such as how a context is loaded, is RDFLib's own.
"""

from rdflib.plugins.shared.jsonld.context import Context
from rdflib.plugins.shared.jsonld.keys import CONTEXT, ID

from ._rdf12_output import second_copy

DIRECTION = "@direction"


def _mentions_direction(context):
    if isinstance(context, dict):
        return bool(context.get(DIRECTION)) or any(map(_mentions_direction, context.values()))
    return isinstance(context, list) and any(map(_mentions_direction, context))


class _AnyContext(type):
    def __instancecheck__(cls, instance):
        # RDFLib tells a finished context from the source of one with this name.
        return isinstance(instance, Context)


# RDFLib makes the context of a node or a term by the name of the class in its module.
_module = second_copy(Context)


class DirectedContext(Context, metaclass=_AnyContext):
    def __init__(self, *arguments, **options):
        # The direction of each term that has one, and under None that of all others.
        self.directions = {}
        self.direction_names = {DIRECTION}
        self.scoped_direction = False
        super().__init__(*arguments, **options)

    _subcontext = _module.Context._subcontext

    def load(self, source, *arguments, **options):
        if self.parent is not None:
            self.directions = dict(self.parent.directions)
            self.direction_names = set(self.parent.direction_names)
        super().load(source, *arguments, **options)

    def _clear(self):
        super()._clear()
        self.directions = {}
        self.direction_names = {DIRECTION}

    def _read_term(self, source, name, dfn, protected=False):
        if name == DIRECTION:
            self.directions[None] = dfn
            return
        previous = self.terms.get(name)
        super()._read_term(source, name, dfn, protected)
        if previous is not None and self.terms.get(name) is previous:
            # The previous term is protected.
            return
        self.directions.pop(name, None)
        self.direction_names.discard(name)
        if DIRECTION in (dfn, dfn.get(ID) if isinstance(dfn, dict) else None):
            self.direction_names.add(name)
        elif isinstance(dfn, dict):
            if DIRECTION in dfn:
                self.directions[name] = dfn[DIRECTION]
            # RDFLib doesn't write with the context of a term, but readers use it.
            self.scoped_direction |= _mentions_direction(dfn.get(CONTEXT))

    def direction_of(self, name):
        """The direction of a string without one of its own in this member."""
        return self.directions.get(name, self.directions.get(None))

    def gives_direction(self):
        return self.scoped_direction or any(self.directions.values())

    def gives_direction_to(self, predicate, language):
        """Whether readers add a direction to a string that RDFLib writes for this predicate."""
        term = self.find_term(str(predicate), None, language=language)
        name = term.name if term else self.to_symbol(predicate)
        if not term:
            term = self.terms.get(name)
            if term and (term.type or term.container):
                name = str(predicate)
        return self.scoped_direction or bool(self.direction_of(name))


_module.Context = DirectedContext
