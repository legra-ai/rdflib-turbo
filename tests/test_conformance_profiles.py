"""The installed provider is the sole conformance registry authority."""

import pytest
from rdflib_turbo import inspect_conformance, resolve_conformance

COMPAT = "compat=rdflib@7.6.0,owlrl@7.6.2,pyshacl@0.40.2"
STANDARDS = "rdf=1.2@2026-11-16;sparql-query=1.2@2026-12-01;shacl-core=1.2@2026-11-26"


def test_current_inspection_and_resolution_are_immutable_and_consistent():
    info = inspect_conformance()
    assert info.requested == info.canonical == info.kind == "current"
    assert info.available
    assert info.unavailable_reason is None
    assert info.specifications == info.reference_versions == []
    assert info.policy_id.startswith("turbo-conformance/1;provider=")
    assert resolve_conformance().policy_id == info.policy_id
    assert inspect_conformance(" \tcurrent \n").policy_id == info.policy_id
    with pytest.raises(AttributeError):
        info.canonical = "other"


@pytest.mark.parametrize("profile", [COMPAT, STANDARDS, "rdf=1.1;rdfs=1.1"])
def test_declared_targets_are_inspectable_but_cannot_be_activated(profile):
    info = inspect_conformance(profile)
    assert info.requested == profile
    assert not info.available
    assert info.policy_id is None
    assert "not activated" in info.unavailable_reason
    assert info.kind in {"compatibility", "standards"}
    with pytest.raises(NotImplementedError, match="supported alternative: current"):
        resolve_conformance(profile)


def test_reference_bundle_is_complete_and_not_a_standards_certificate():
    info = inspect_conformance("compat = pyshacl@0.40.2, rdflib@7.6.0, owlrl@7.6.2")
    assert info.canonical == COMPAT
    assert info.reference_versions == [
        ("rdflib", "7.6.0"),
        ("owlrl", "7.6.2"),
        ("pyshacl", "0.40.2"),
    ]
    assert info.specifications == []
    copied = info.reference_versions
    copied.clear()
    assert len(info.reference_versions) == 3


def test_selected_documents_and_order_are_fixed_and_missing_modules_disabled():
    info = inspect_conformance(
        "shacl-core=1.2@2026-11-26; rdf=1.2@2026-11-16; sparql-query=1.2@2026-12-01"
    )
    assert info.canonical == STANDARDS
    assert info.reference_versions == []
    assert [row[0] for row in info.specifications] == ["rdf", "sparql-query", "shacl-core"]
    assert all(uri.startswith("https://www.w3.org/TR/2026/") for _, _, uri in info.specifications)


@pytest.mark.parametrize(
    "profile",
    [
        "",
        "strict",
        "latest",
        "rdf=1.2",
        "rdf=1.1;rdf=1.1",
        "compat=rdflib@7.6.0",
        "rdf=1.1;sparql-query=1.2@2026-12-01",
        "é" * 513,
    ],
)
@pytest.mark.parametrize("operation", [inspect_conformance, resolve_conformance])
def test_invalid_requests_raise_before_resolution(profile, operation):
    with pytest.raises(ValueError, match=r"[Cc]onformance"):
        operation(profile)


def test_profiles_reject_non_string_input():
    with pytest.raises(TypeError):
        inspect_conformance(None)
