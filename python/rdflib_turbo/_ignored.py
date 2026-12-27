"""The log of what a document had that was ignored."""

import contextlib
import logging

_logger = logging.getLogger("rdflib_turbo")


def log_ignored(warnings):
    """Warn of each, once the document is stored and no lock is held."""
    for warning in warnings:
        # The document has been read: a failing handler must not undo that.
        with contextlib.suppress(Exception):
            _logger.warning("%s", warning)
