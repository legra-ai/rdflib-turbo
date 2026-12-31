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


def tell_ignored(graph, warnings):
    """Warn of each now, or after the commit of the caller, who collects them."""
    staged = getattr(graph, "_ignored", None)
    if staged is None:
        log_ignored(warnings)
    else:
        staged.extend(warnings)
