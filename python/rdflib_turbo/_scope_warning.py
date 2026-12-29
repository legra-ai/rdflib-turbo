"""The warning for a subquery that hides a variable which RDFLib does not hide."""

import sys
import warnings
from functools import lru_cache


class SubqueryScopeWarning(UserWarning):
    """A subquery uses a variable of the pattern around it, but does not return it."""


@lru_cache(maxsize=256)
def _tied(source):
    from ._native import tied_variables

    return tied_variables(source)


def warn_of_hidden_variables(source, given=()):
    """Warn if RDFLib can give this query or update other rows; `given` names are not hidden."""
    if (found := _tied(source)) is None:
        return
    names, in_aggregate = found
    given = {str(name) for name in given}
    names = [f"?{name}" for name in names if name not in given]
    if not names:
        return
    names = " and ".join(names)
    message = (
        f"This can give other rows than RDFLib: a subquery uses {names} but does not return it. "
        f"RDFLib would tie {names} to the outer {names}; in SPARQL 1.1 (section 12) they are "
        f"different variables. To use the outer value, return {names} from the subquery"
    )
    if in_aggregate:
        message += (
            f" and add {names} to GROUP BY; a row without matches then has no count instead of 0"
        )
    # Point at the program, not at this package.
    level, frame = 1, sys._getframe()
    while frame and frame.f_globals.get("__name__", "").partition(".")[0] == __package__:
        level, frame = level + 1, frame.f_back
    warnings.warn(f"{message}. Otherwise rename it.", SubqueryScopeWarning, stacklevel=level)


def warn_of_prepared(query, given):
    """The same for a query of prepareQuery, from the text that RDFLib keeps."""
    arguments = getattr(query, "_original_args", None)
    if arguments and isinstance(arguments[0], str):
        text, prefixes, base = arguments
        header = f"BASE <{base}>\n" if base else ""
        header += "".join(f"PREFIX {name}: <{iri}>\n" for name, iri in (prefixes or {}).items())
        warn_of_hidden_variables(header + text, given)
