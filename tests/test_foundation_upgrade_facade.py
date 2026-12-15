"""One unchanged published facade must admit both original SDK versions."""

import hashlib
import json
import sys
import zipfile
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_upgrade_facade as facade


def wheel(tmp_path, requirements):
    source = tmp_path / "source"
    package = source / "python/pyshacl_turbo"
    package.mkdir(parents=True)
    payload = {"pyshacl_turbo/__init__.py": b"original", "pyshacl_turbo/_native.py": b"binding"}
    for name, data in payload.items():
        (source / "python" / name).write_bytes(data)
    path = tmp_path / "pyshacl_turbo-0.10.25-py3-none-any.whl"
    with zipfile.ZipFile(path, "w") as archive:
        for name, data in payload.items():
            archive.writestr(name, data)
        archive.writestr(
            "pyshacl_turbo-0.10.25.dist-info/WHEEL",
            "Root-Is-Purelib: true\nTag: py3-none-any\n",
        )
        archive.writestr(
            "pyshacl_turbo-0.10.25.dist-info/METADATA",
            "Name: pyshacl-turbo\nVersion: 0.10.25\n"
            + "".join(f"Requires-Dist: {requirement}\n" for requirement in requirements),
        )
    authority = {
        "python/" + name: hashlib.sha256(data).hexdigest() for name, data in payload.items()
    }
    return path, source, authority


def test_published_peer_admits_both_provider_versions_without_rewriting_bytes(tmp_path):
    path, source, authority = wheel(
        tmp_path,
        ["rdflib-turbo<0.3,>=0.2.0a71", 'rdflib-turbo<0.3,>=0.2.0a71; extra == "test"'],
    )
    before = path.read_bytes()
    facade.verify_wheel(path, source, authority)
    assert path.read_bytes() == before


@pytest.mark.parametrize(
    "requirements",
    [
        ["rdflib-turbo==0.2.1"],
        ["rdflib-turbo==0.2.0a71"],
        ["rdflib-turbo<0.3,>=0.2.0a71"] * 2,
        ["rdflib-turbo @ https://example.invalid/provider.whl"],
        [],
    ],
)
def test_head_only_or_substituted_peer_requirements_are_rejected(tmp_path, requirements):
    path, source, authority = wheel(tmp_path, requirements)
    with pytest.raises(ValueError, match="both original providers"):
        facade.verify_wheel(path, source, authority)


def test_changed_package_payload_is_rejected(tmp_path):
    path, source, authority = wheel(
        tmp_path,
        ["rdflib-turbo<0.3,>=0.2.0a71", 'rdflib-turbo<0.3,>=0.2.0a71; extra == "test"'],
    )
    (source / "python/pyshacl_turbo/_native.py").write_bytes(b"substitution")
    with pytest.raises(ValueError, match="payload"):
        facade.verify_wheel(path, source, authority)


@pytest.mark.parametrize("defect", [None, "version", "checksum", "duplicate"])
def test_registry_selection_is_the_explicit_original_release(defect):
    entry = {
        "filename": "pyshacl_turbo-0.10.25-py3-none-any.whl",
        "packagetype": "bdist_wheel",
        "digests": {"sha256": facade.FACADE["wheel_sha256"]},
    }
    record = {"info": {"version": "0.10.25"}, "urls": [entry]}
    if defect == "version":
        record["info"]["version"] = "0.10.26"
    elif defect == "checksum":
        entry["digests"]["sha256"] = "0" * 64
    elif defect == "duplicate":
        record["urls"].append(json.loads(json.dumps(entry)))
    if defect:
        with pytest.raises(ValueError, match="original published facade"):
            facade.registry_entry(record)
    else:
        assert facade.registry_entry(record) == entry
