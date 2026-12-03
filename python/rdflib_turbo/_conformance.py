"""Typed exports of the sole native profile authority."""

from ._native import ConformanceInfo, inspect_conformance, resolve_conformance

__all__ = ["ConformanceInfo", "inspect_conformance", "resolve_conformance"]

# Omitted selection inherits an existing owner; explicit values go to native code.
_UNSET = object()


def _options(conformance):
    return {} if conformance is _UNSET else {"conformance": conformance}


def _require(native, conformance):
    if conformance is not _UNSET:
        native.require_conformance(conformance)
