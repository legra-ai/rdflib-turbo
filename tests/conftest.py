"""Differential tests compare rdflib-turbo with the real rdflib: the aliases stay off.

The wheel installs ``rdflib_turbo_alias.pth``, which would otherwise serve
``rdflib.Graph`` from rdflib-turbo and make every comparison compare Turbo with
itself (ADR 0081). The switches are read on every lookup and inherited by
subprocesses; the import-alias tests turn the overlay on explicitly.
"""

import os
import sys

for _switch in ("RDFLIB_TURBO_ALIAS", "OWLRL_TURBO_ALIAS", "PYSHACL_TURBO_ALIAS"):
    os.environ[_switch] = "0"

if getattr(sys.modules.get("rdflib"), "__turbo__", False):
    raise RuntimeError("rdflib was imported through the alias before the test switches applied")
