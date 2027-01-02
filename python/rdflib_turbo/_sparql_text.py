"""RDFLib's parser of SPARQL text, for one thread at a time.

RDFLib reads SPARQL with pyparsing, which finds out how to call each part of a grammar when that
part first reads something: it tries with fewer arguments until one call works. Two threads that try
at once can both count down, skip the right number, and leave the part wrong for the rest of the
process. Each query that needs it then ends with a TypeError.
"""

import os
from contextlib import contextmanager
from threading import RLock

from pyparsing import ParserElement
from rdflib.plugins.sparql.parser import parseQuery, parseUpdate

# Only the parser runs under it, not the translation or the evaluation. The parser calls no code of
# the program, except one for the numbers in the text, if it registered that with rdflib.term.bind.
READING_SPARQL = RLock()
# Such a function can query too: in its own thread it has the lock already, but it can also wait for
# another thread that queries, or for a lock of the program. So nobody waits longer than so many
# seconds, and then reads without the lock. The thread that has it is inside a call then, so it has
# found out how to call that part. Reading a long text can also take so long.
LONGEST_WAIT = 10


def _in_the_child():
    """Free the lock and those of pyparsing: the thread that had one doesn't exist here.

    What that thread has found out is right as far as it goes, and this process goes on from there.
    pyparsing empties its caches at the start of each parse, and takes a lock for that.
    """
    for lock in (
        READING_SPARQL,
        ParserElement.packrat_cache_lock,
        ParserElement.recursion_lock,
    ):
        if not lock._is_owned():
            lock._at_fork_reinit()


if hasattr(os, "register_at_fork"):  # Windows has no fork.
    os.register_at_fork(after_in_child=_in_the_child)


@contextmanager
def _reading():
    has_it = READING_SPARQL.acquire(timeout=LONGEST_WAIT)
    try:
        yield
    finally:
        if has_it:
            READING_SPARQL.release()


def parse_query(text):
    """RDFLib's parse tree of a query."""
    with _reading():
        return parseQuery(text)


def parse_update(text):
    """RDFLib's parse tree of an update."""
    with _reading():
        return parseUpdate(text)
