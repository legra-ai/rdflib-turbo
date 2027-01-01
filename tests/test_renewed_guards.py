"""What a forked child does with the guard of the prefixes, tested without a fork."""

import threading

import pytest
import rdflib
from rdflib_turbo import _namespaces


@pytest.fixture
def forked(monkeypatch):
    """What a fork does in the child, here in the process of the test."""
    for name in ("_forks", "_forked_by", "_renewing"):
        monkeypatch.setattr(_namespaces, name, getattr(_namespaces, name))
    return _namespaces._in_the_child


def test_a_guard_that_another_thread_had_is_renewed_and_its_change_finished(forked):
    bindings = _namespaces.NamespaceBindings({"a": rdflib.URIRef("urn:old")})
    old = bindings._guard

    def begin():
        old.acquire()
        bindings._change = "a", rdflib.URIRef("urn:old"), "b", rdflib.URIRef("urn:new")
        bindings._namespaces.pop("a")

    thread = threading.Thread(target=begin)
    thread.start()
    thread.join()
    forked()
    assert bindings.items() == (("b", rdflib.URIRef("urn:new")),)
    assert bindings.prefix(rdflib.URIRef("urn:new")) == "b"
    assert bindings._guard is not old
    # Another thread of the child can have renewed it already.
    assert bindings._renew_guard() is bindings._guard
    forked()
    assert len(bindings.items()) == 1


def test_a_guard_that_the_forking_thread_has_stays(forked):
    bindings = _namespaces.NamespaceBindings({})
    guard = bindings._guard
    with guard:
        forked()
        assert bindings.items() == ()
        assert bindings._guard is guard and guard._is_owned()
    assert not guard._is_owned()


def test_maps_that_disagree_give_the_error_of_rdflib():
    bindings = _namespaces.NamespaceBindings({"a": rdflib.URIRef("urn:a")})
    bindings._prefixes[rdflib.URIRef("urn:b")] = "gone"
    with pytest.raises(KeyError, match="gone"):
        bindings.bind("a", "urn:b")
    assert bindings.items() == (("a", rdflib.URIRef("urn:a")),)
