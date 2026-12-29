"""Borrow native graph views through report acceptance and atomic rule writes."""

import json
from contextlib import contextmanager

from rdflib.graph import Dataset as RDFLibDataset

from . import _native
from ._inoculation import _native_ontology, _rule_preparation, _staged
from .store import Transaction

_ERROR_NAMESPACE = "http://www.daml.org/2002/03/agents/agent-ont#"


def _unique_settings(pairs):
    settings = {}
    for key, value in pairs:
        if key in settings:
            raise ValueError(f"duplicate field {key}")
        settings[key] = value
    return settings


def _bound_settings(settings, namespaces):
    """The settings with the prefixes of this moment, which the whole report then uses."""
    value = json.loads(settings, object_pairs_hook=_unique_settings)
    if not isinstance(value, dict):
        raise ValueError("Expected a validation settings object")
    if "data_namespaces" in value:
        raise ValueError("Graph validation owns its data_namespaces settings")
    value["data_namespaces"] = list(namespaces.items())
    return json.dumps(value)


def _preinfers(settings):
    """Whether bound settings request pySHACL pre-inference before rules."""
    return json.loads(settings).get("inference") not in (None, "none")


class GraphValidation:
    @contextmanager
    def _expand_shared_shapes(self, program, settings, inplace, ontology=None):
        """pySHACL rule expansion: inoculate `ontology`, pre-infer, then expand rules."""
        backend = self.store.backend
        namespaces = self.store._namespaces
        try:
            if not inplace:
                result = self.copy()
                with result._expand_shared_shapes(program, settings, True, *_staged(ontology)) as (
                    _,
                    warnings,
                ):
                    yield result, warnings
            elif isinstance(backend, Transaction):
                scope = None if isinstance(self, RDFLibDataset) else self.store._graph(self)
                visible = namespaces if ontology is None else ontology.merged(namespaces)
                bound = _bound_settings(settings, visible)
                prepared = program.prepare_rules_transaction(
                    backend._native, bound, scope, **_rule_preparation(ontology)
                )
                yield self, prepared.output()
                diagnostics = _preinfers(bound) and prepared.has_diagnostics()
                self._bind_staged_namespaces(namespaces, ontology, diagnostics)
                prepared.accept()
            else:
                with self.transaction() as transaction:
                    with transaction._expand_shared_shapes(
                        program, settings, True, *_staged(ontology)
                    ) as (_, warnings):
                        yield self, warnings
        except BaseException:
            if isinstance(backend, Transaction):
                backend._native.rollback()
            raise

    def _bind_staged_namespaces(self, namespaces, ontology, diagnostics):
        """Bind what pySHACL binds when its staged rows are written in place."""
        if ontology is not None:
            # pySHACL binds the ontology prefixes the data graph lacked.
            for prefix, namespace in ontology.missing(namespaces.items()):
                self.bind(prefix, namespace)
        if diagnostics:
            self.bind("err", _ERROR_NAMESPACE)

    def _compile_shared_shapes(self, advanced, *, conditional_shapes=False, use_shapes=()):
        """Compile this graph's shapes; ``use_shapes`` limits them as in pySHACL."""
        backend = self.store.backend
        if isinstance(backend, Transaction):
            raise NotImplementedError(
                "Compiling shapes from pending transactions is not implemented"
            )
        namespaces = self.store._namespaces
        captured = tuple((prefix, str(namespace)) for prefix, namespace in namespaces.items())
        scope = None if isinstance(self, RDFLibDataset) else self.store._graph(self)
        program = backend._native.compile_shapes(
            advanced,
            True,
            list(captured),
            scope,
            _policy=_native.shacl._REGEX_POLICY,
            **({"conditional_shapes": True} if conditional_shapes else {}),
            **({"use_shapes": list(use_shapes)} if use_shapes else {}),
        )
        return program, captured

    @contextmanager
    def _validate_shared_shapes(self, program, settings, inplace, ontology=None):
        backend = self.store.backend
        namespaces = self.store._namespaces
        try:
            native_ontology = _native_ontology(ontology)
            visible = namespaces if ontology is None else ontology.merged(namespaces)
            bound_settings = _bound_settings(settings, visible)
            if isinstance(backend, Transaction):
                scope = None if isinstance(self, RDFLibDataset) else self.store._graph(self)
                prepared = program.prepare_transaction(
                    backend._native, bound_settings, inplace, scope, ontology=native_ontology
                )
                yield prepared.output()
                if inplace:
                    self._bind_staged_namespaces(namespaces, ontology, prepared.has_diagnostics())
                prepared.accept()
            elif inplace:
                with self.transaction() as transaction:
                    with transaction._validate_shared_shapes(
                        program, settings, True, *_staged(ontology)
                    ) as result:
                        yield result
            else:
                scope = None if isinstance(self, RDFLibDataset) else self.store._graph(self)
                yield program.validate_store(
                    backend._native, bound_settings, False, scope, ontology=native_ontology
                )
        except BaseException:
            if isinstance(backend, Transaction):
                backend._native.rollback()
            raise
