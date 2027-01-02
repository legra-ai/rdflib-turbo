"""Modules that are loaded when they are first needed, while no fork happens.

Python has a lock for each module while a thread loads it. A forked child has that lock, but not
the thread that would free it, so it waits for ever if it needs the module. A fork therefore waits
until nobody loads one here.

The package itself imports this, so a package that builds on this one registers its locks later. A
fork then takes theirs first and this one last, as a thread does that loads something for them.
"""

import os
import sys
import warnings
from contextlib import contextmanager
from importlib import import_module
from threading import RLock

# A plugin of RDFLib is code of others, which can wait for another thread while it is loaded. So
# nobody waits longer than so many seconds. To load everything takes a fraction of one.
LONGEST_WAIT = 10
LOADING = RLock()
# bounded: the modules that this package names.
_loaded = set()


def load(name):
    """A module of this package or of RDFLib that is not needed from the start."""
    module = sys.modules.get(name) if name in _loaded else None
    if module is None:
        with loading():
            module = import_module(name)
            # A module that asks for itself gets it unfinished, and can still fail.
            if not getattr(module.__spec__, "_initializing", False):
                _loaded.add(name)
    return module


def plugin_class(name, kind):
    """RDFLib's `plugin.get`, which loads the module of the plugin."""
    from rdflib import plugin

    # RDFLib keeps the class there after the first use.
    if getattr(plugin._plugins.get((name, kind)), "_class", None) is not None:
        return plugin.get(name, kind)
    with loading():
        found = plugin.get(name, kind)
        if hasattr(sys.modules.get(found.__module__), "make_parser"):
            # Python's own reader of XML, which that function loads during the first parse.
            load("xml.sax.expatreader")
        return found


@contextmanager
def loading():
    """Around everything else that can load a module, such as a plugin of RDFLib."""
    has_it = LOADING.acquire(timeout=LONGEST_WAIT)
    try:
        yield
    finally:
        if has_it:
            LOADING.release()


def _before_fork():
    if not LOADING.acquire(timeout=LONGEST_WAIT):
        # An error here would not stop the fork: Python only prints it.
        warnings.warn(
            f"rdflib-turbo has been loading a module for {LONGEST_WAIT} seconds, and this fork "
            "waits no longer. If the child needs that module, it can wait for ever.",
            RuntimeWarning,
            stacklevel=2,
        )


def _in_the_parent():
    # The fork didn't get it if it waited too long.
    if LOADING._is_owned():
        LOADING.release()


def _in_the_child():
    if LOADING._is_owned():
        # Not a new start: the thread that forks can itself be loading something.
        LOADING.release()
    else:
        LOADING._at_fork_reinit()


if hasattr(os, "register_at_fork"):  # Windows has no fork.
    os.register_at_fork(
        before=_before_fork, after_in_parent=_in_the_parent, after_in_child=_in_the_child
    )
