"""The statements an inference call leaves in its destination (ADR 0089)."""

from enum import StrEnum
from typing import Final


class InferenceOutput(StrEnum):
    """Which derived statements ``infer`` and ``infer_delta`` write.

    The closure is the same for both: ordinary conclusions that depend on a
    statement with a literal subject are derived and written either way.
    ``ORDINARY`` is the default (ADR 0089).
    """

    ORDINARY = "ordinary"
    """New facts only: no literal subject, and no statement the call already read."""

    GENERALIZED = "generalized"
    """Everything the Python reference writes: generalized RDF statements with a
    literal subject, and the literal-valued statements and axioms it repeats in a
    separate destination."""


DEFAULT_OUTPUT: Final = InferenceOutput.ORDINARY
