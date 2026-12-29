"""The warning for a subquery that RDFLib gives values from outside."""

import sys
import warnings
from functools import lru_cache


class SubqueryScopeWarning(UserWarning):
    """A subquery can give other rows than in RDFLib, which gives it values from outside."""


_REPAIRS = "https://github.com/legra-ai/rdflib-turbo#subqueries-that-use-outer-variables"


@lru_cache(maxsize=256)
def _tied(source):
    from ._native import tied_variables

    return tied_variables(source)


def warn_of_hidden_variables(source, given=()):
    """Warn if RDFLib can give this query or update other rows; subqueries see `given` names."""
    if (found := _tied(source)) is None:
        return
    names, returning_helps = found
    given = {str(name) for name in given}
    names = [f"?{name}" for name in names if name not in given]
    if not names:
        return
    names = " and ".join(names)
    message = (
        f"This can give other rows than RDFLib, which gives a subquery the outer value of {names}. "
        "In SPARQL 1.1 (section 12) a subquery is evaluated on its own. "
    )
    if returning_helps:
        message += f"For RDFLib's rows, return {names} from the subquery. More: {_REPAIRS}"
    else:
        message += f"For RDFLib's rows, see {_REPAIRS}"
    # Point at the program, not at this package.
    level, frame = 1, sys._getframe()
    while frame and frame.f_globals.get("__name__", "").partition(".")[0] == __package__:
        level, frame = level + 1, frame.f_back
    warnings.warn(message, SubqueryScopeWarning, stacklevel=level)


def warn_of_prepared(query, given):
    """The same for a query of prepareQuery, from the text that RDFLib keeps."""
    arguments = getattr(query, "_original_args", None)
    if arguments and isinstance(arguments[0], str):
        text, prefixes, base = arguments
        header = f"BASE <{base}>\n" if base else ""
        header += "".join(f"PREFIX {name}: <{iri}>\n" for name, iri in (prefixes or {}).items())
        warn_of_hidden_variables(header + text, given)
