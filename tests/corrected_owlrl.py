"""owlrl 7.6.2 with the bugs corrected that the native runtime doesn't copy (ADR 0095).

The parity tests compare with these classes, so everything outside the corrected
lines still has to match the original exactly. owlrl's own tables stay untouched:
each class changes only what docs/owlrl-bugs.md names. Lexical validity is not corrected here:
its expected answers come from XML Schema, in the native tests.
"""

import re
from itertools import permutations

import owlrl
from owlrl.OWLRL import OWLRL_Semantics as OriginalOWLRL
from owlrl.XsdDatatypes import OWL_RL_Datatypes
from rdflib import OWL, RDF, RDFS, XSD

CONTAINER = re.compile(re.escape(str(RDF)) + r"_([1-9][0-9]*)")
CONTIGUOUS_LIMIT = 100_000


class CorrectedRules:
    """Overrides shared by the three closure classes."""

    def __init__(self, graph, *arguments, **options):
        super().__init__(graph, *arguments, **options)
        found = (CONTAINER.fullmatch(str(predicate)) for predicate in self.graph.predicates())
        self.used = {int(match[1]) for match in found if match}
        largest = max(self.used, default=0)
        self.IMaxNum = largest if largest <= CONTIGUOUS_LIMIT else 0

    def add_axioms(self):
        super().add_axioms()
        for index in () if self.IMaxNum else self.used:
            described = RDF[f"_{index}"]
            self.destination.add((described, RDF.type, RDF.Property))
            self.destination.add((described, RDF.type, RDFS.ContainerMembershipProperty))
            self.destination.add((described, RDFS.domain, RDFS.Resource))
            self.destination.add((described, RDFS.range, RDFS.Resource))

    def add_d_axioms(self):
        super().add_d_axioms()
        for name in (XSD.nonNegativeInteger, XSD.negativeInteger):
            self.destination.add((name, RDF.type, RDFS.Datatype))

    def rules(self, triple, cycle):
        super().rules(triple, cycle)
        if isinstance(self, OriginalOWLRL) and triple[1] == RDF.type:
            if triple[2] == OWL.AllDifferent:
                self.last_member_is_different(triple[0])
            elif triple[2] == OWL.AllDisjointProperties:
                self.last_property_is_disjoint(triple[0])

    def _whole_list(self, head):
        """The members of a list whose cells all have rdf:first and end in rdf:nil."""
        members = []
        for cell in self.graph.transitive_objects(head, RDF.rest):
            first = self.graph.value(cell, RDF.first)
            if cell == RDF.nil or first is None:
                break
            members.append(first)
            if (cell, RDF.rest, RDF.nil) in self.graph:
                return members
        self._list(head)  # raises ValueError for a loop
        return []

    def _property_chain(self, prop, head):
        if self._whole_list(head):
            super()._property_chain(prop, head)

    def _properties(self, triple, cycle):
        described, predicate, head = triple
        if predicate != OWL.hasKey:
            super()._properties(triple, cycle)
            return
        keys = self._whole_list(head)
        instances = list(self.graph.subjects(RDF.type, described)) if keys else []
        for left, right in permutations(instances, 2):
            if all(
                set(self.graph.objects(left, key)) & set(self.graph.objects(right, key))
                for key in keys
            ):
                self.store_triple((left, OWL.sameAs, right))

    def _classes(self, triple, cycle):
        described, predicate, head = triple
        if predicate != OWL.intersectionOf:
            super()._classes(triple, cycle)
            return
        if members := self._whole_list(head):
            for item in self.graph.subjects(RDF.type, members[0]):
                if all((item, RDF.type, member) in self.graph for member in members):
                    self.store_triple((item, RDF.type, described))
        for item in self.graph.subjects(RDF.type, described):
            for member in self._list(head):
                self.store_triple((item, RDF.type, member))

    def last_member_is_different(self, declaration):
        for prop in (OWL.members, OWL.distinctMembers):
            for head in self.graph.objects(declaration, prop):
                *others, last = self._list(head) or [None]
                for other in others:
                    same = (other, OWL.sameAs, last), (last, OWL.sameAs, other)
                    if other != last and any(statement in self.graph for statement in same):
                        self.add_error(
                            "'sameAs' and 'AllDifferent' cannot be used on the same "
                            f"subject-object pair: ({other}, {last})"
                        )

    def last_property_is_disjoint(self, declaration):
        for head in self.graph.objects(declaration, OWL.members):
            *others, last = self._list(head) or [None]
            for other in others:
                for s, o in self.graph.subject_objects(other):
                    if (s, last, o) in self.graph:
                        self.add_error(
                            "Disjoint properties in an 'AllDisjointProperties' are not really "
                            f"disjoint: ({s}, {other},{o}) and ({s},{last},{o})"
                        )

    def _class_axioms(self, triple, cycle):
        super()._class_axioms(triple, cycle)
        left, predicate, right = triple
        if predicate != OWL.complementOf:
            return
        message = f"Violation of complementarity for classes {left} and {right} on element "
        if message + str(right) in self.error_messages:
            self.error_messages.remove(message + str(right))
            for element in self.graph.subjects(RDF.type, left):
                if (element, RDF.type, right) in self.graph:
                    self.add_error(message + str(element))


class RDFS_Semantics(CorrectedRules, owlrl.RDFS_Semantics):
    pass


class OnlyDatatypesAreDatatypes:
    """dt-type1 is about datatypes; owlrl also applies it to owl:sameAs aliases of literals."""

    in_datatype_rules = False

    def one_time_rules(self):
        self.in_datatype_rules = True
        super().one_time_rules()
        self.in_datatype_rules = False

    def store_triple(self, triple):
        subject, predicate, value = triple
        declared = self.in_datatype_rules and (predicate, value) == (RDF.type, RDFS.Datatype)
        if not declared or subject in OWL_RL_Datatypes:
            super().store_triple(triple)


class OWLRL_Semantics(OnlyDatatypesAreDatatypes, CorrectedRules, owlrl.OWLRL_Semantics):
    pass


class RDFS_OWLRL_Semantics(OnlyDatatypesAreDatatypes, CorrectedRules, owlrl.RDFS_OWLRL_Semantics):
    pass
