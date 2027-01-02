"""What ``SILENT`` hides, in ``LOAD`` and in ``SERVICE`` (ADRs 0096 and 0101)."""

from http.client import HTTPException

from ._native import TripleTermNestingError

_FAILURES = (OSError, HTTPException, UnicodeError, TripleTermNestingError)


def is_failure(error: Exception) -> bool:
    """Whether an address, or the document or answer there, cannot be used.

    Any other error is a mistake or limit on our side, or comes from the program, for
    example from a signal handler that ends what takes too long. It is never hidden.
    """
    # Python's libraries and our readers raise a plain ValueError for an address or a
    # document with a mistake. A program can derive its own error from that.
    return isinstance(error, _FAILURES) or type(error) is ValueError
