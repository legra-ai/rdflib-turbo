"""Transactional Oxigraph storage owned by the shared native extension."""

from contextlib import contextmanager
from copy import deepcopy
from os import fspath

from ._conformance import _UNSET, _require
from ._inoculation import _native_ontology, _rule_preparation, _staged
from ._native import NativeStore
from ._operations import GraphOperations
from ._output import DEFAULT_OUTPUT, InferenceOutput


class ValidationError(ValueError):
    """A transaction failed its SHACL commit gate; all pending changes were aborted."""

    def __init__(self, report, text):
        super().__init__(text)
        self.report = report
        self.text = text


class InferenceOperations(GraphOperations):
    """Shared inference entry point for a store and its active transaction."""

    @contextmanager
    def _expand_shared_shapes(self, program, settings, inplace, ontology=None):
        """pySHACL rule expansion: inoculate `ontology`, pre-infer, then expand rules."""
        try:
            if not inplace:
                result = Store._from_native(self._native.fork_graph(None))
                with result._expand_shared_shapes(program, settings, True, *_staged(ontology)) as (
                    _,
                    warnings,
                ):
                    yield result, warnings
            elif isinstance(self, Transaction):
                prepared = program.prepare_rules_transaction(
                    self._native, settings, **_rule_preparation(ontology)
                )
                yield self, prepared.output()
                prepared.accept()
            else:
                with self.transaction() as transaction:
                    with transaction._expand_shared_shapes(
                        program, settings, True, *_staged(ontology)
                    ) as (_, warnings):
                        yield self, warnings
        except BaseException:
            if isinstance(self, Transaction):
                self._native.rollback()
            raise

    def infer(
        self,
        *,
        inference="owlrl",
        destination=None,
        axiomatic_triples=False,
        datatype_axioms=False,
        prior_error_messages=None,
        output=DEFAULT_OUTPUT,
        conformance=_UNSET,
    ):
        """Expand the graph union; write new facts to destination (default graph if omitted).

        Execution errors abort the entire transaction, including preceding writes.
        Existing statements retain their original contexts. ``output`` selects new
        RDF facts only (``InferenceOutput.ORDINARY``, the default) or the Python
        reference's generalized output (``InferenceOutput.GENERALIZED``).
        """
        self._last_inference = None
        try:
            _require(self._native, conformance)
            self._last_inference = self._native.infer(
                inference,
                destination,
                axiomatic_triples=axiomatic_triples,
                datatype_axioms=datatype_axioms,
                prior_error_messages=prior_error_messages,
                output=InferenceOutput(output),
            )
        except BaseException:
            if isinstance(self, Transaction):
                self._native.rollback()
            raise
        return self


class Transaction(InferenceOperations):
    """A scoped view of a store, including this transaction's uncommitted changes.

    The enclosing context commits on success and aborts on any exception. A failed
    native operation aborts the transaction even if its exception is caught.
    Handles cannot be reused after the context exits. No base dataset is copied.
    """

    def __init__(self, native):
        self._native = native
        self._last_inference = None

    @contextmanager
    def _validate_shared_shapes(self, program, settings, inplace, ontology=None):
        try:
            prepared = program.prepare_transaction(
                self._native, settings, inplace, ontology=_native_ontology(ontology)
            )
            yield prepared.output()
            prepared.accept()
        except BaseException:
            self._native.rollback()
            raise

    def __reduce_ex__(self, protocol):
        raise TypeError(
            "a graph inside a transaction can't be pickled or deep-copied: "
            "commit first, or use graph.copy()"
        )

    def update(self, source, *, conformance=_UNSET):
        """Execute SPARQL Update inside the current transaction."""
        _require(self._native, conformance)
        _update(self._native, source)
        return self


def _update(native, source):
    _functions.refuse_raw(source)
    native.update(source, functions=_functions.registered())


class Store(InferenceOperations):
    """An in-memory Oxigraph store, or a persistent RocksDB store at path.

    This storage API supports queries, atomic mutations and direct inference.
    pyshacl-turbo validates this store or its open transaction without copying
    the base dataset. Optional transaction shapes gate the atomic commit.
    """

    _persistent = False

    def __init__(self, path=None, *, conformance="current"):
        self._native = NativeStore(None if path is None else fspath(path), conformance=conformance)
        self._last_inference = None
        if path is not None:
            self._persistent = True

    @contextmanager
    def _validate_shared_shapes(self, program, settings, inplace, ontology=None):
        if inplace:
            with self.transaction() as transaction:
                with transaction._validate_shared_shapes(
                    program, settings, True, *_staged(ontology)
                ) as result:
                    yield result
        else:
            yield program.validate_store(
                self._native, settings, False, ontology=_native_ontology(ontology)
            )

    @classmethod
    def read_only(cls, path, *, conformance="current"):
        """Opens a read-only store from disk.

        Several processes can have it open at the same time. It must not be open while a
        process writes to it: what is read then is undefined.
        """
        store = cls._from_native(NativeStore(fspath(path), conformance=conformance, read_only=True))
        store._persistent = True
        return store

    @classmethod
    def _from_native(cls, native):
        instance = cls.__new__(cls)
        instance._native = native
        instance._last_inference = None
        return instance

    def _travels(self):
        if self._persistent:
            raise TypeError(
                "a store on disk can't be pickled or deep-copied: send its path and open it "
                "there, or use graph.copy() for a copy in memory"
            )

    def __getstate__(self):
        # The last inference belongs to this owner, as in `graph.copy()`.
        self._travels()
        return {**self.__dict__, "_native": self._native.pickled(), "_last_inference": None}

    def __setstate__(self, state):
        self.__dict__.update(state, _native=NativeStore.from_pickled(state["_native"]))

    def __copy__(self):
        """Another handle on the same storage."""
        result = self._from_native(self._native)
        result.__dict__.update(self.__dict__)
        return result

    def __deepcopy__(self, memo):
        self._travels()
        result = memo[id(self)] = self._from_native(self._native.fork_graph(None))
        for name, value in self.__dict__.items():
            if name not in ("_native", "_last_inference"):
                result.__dict__[name] = deepcopy(value, memo)
        return result

    def close(self):
        """Release the store; an active transaction must finish first."""
        self._native.close()

    def __enter__(self):
        self._native.ensure_open()
        return self

    def __exit__(self, exc_type, exc_value, traceback):
        self.close()

    def update(self, source, *, conformance=_UNSET):
        """Commit a SPARQL Update atomically, or abort it on error."""
        _require(self._native, conformance)
        _update(self._native, source)
        return self

    @contextmanager
    def transaction(self, *, shapes=None, **validation_options):
        """Commit on normal scope exit; abort on any exception or native failure.

        Queries on the transaction see its own writes. Queries on the store see
        committed state. A second writer on this handle fails immediately.
        Oxigraph buffers the transaction delta in memory, not the base dataset.
        With compiled shapes, validate after the body and before commit. Rule
        additions join the transaction; nonconformance raises ValidationError
        carrying the report. Validation options are passed to shapes.validate.
        """
        if shapes is None and validation_options:
            raise TypeError("validation options require compiled shapes")
        if "inplace" in validation_options:
            raise TypeError("the transaction gate controls inplace=True")
        if shapes is not None and not callable(getattr(shapes, "validate", None)):
            raise TypeError("shapes must provide compiled validation")
        native = self._native.transaction()
        transaction = Transaction(native)
        try:
            yield transaction
            if shapes is not None:
                conforms, report, text = shapes.validate(
                    transaction, inplace=True, **validation_options
                )
                if not conforms:
                    raise ValidationError(report, text)
        except BaseException:
            native.rollback()
            raise
        else:
            native.commit()


# At the end, because that module needs the classes above. Not at the first query: a child that is
# forked while another thread imports a module waits for that import forever.
from . import _functions  # noqa: E402
