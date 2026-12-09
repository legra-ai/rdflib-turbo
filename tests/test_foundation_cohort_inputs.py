"""Exact cohort measurements must reject unrelated source and runtime drift."""

import copy
import hashlib
import io
import sys
import tarfile
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_cohort_inputs import (
    verify_archive_payload,
    verify_locked_cohort,
    verify_runtime_pair,
)


def pair(tmp_path):
    receipts, locks = {}, {}
    for arm in ("base", "head"):
        folder = tmp_path / arm
        folder.mkdir()
        wheel = folder / "provider.whl"
        wheel.write_bytes(arm.encode())
        checksum = hashlib.sha256(wheel.read_bytes()).hexdigest()
        receipts[arm] = {"sdk": str(wheel), "sdk_sha256": checksum}
        locks[arm] = {
            "package": [
                {
                    "name": "rdflib-turbo",
                    "version": "0.2.0a61",
                    "source": {"path": str(wheel)},
                    "wheels": [{"filename": wheel.name, "hash": "sha256:" + checksum}],
                    "dependencies": [{"name": "rdflib"}],
                },
                {
                    "name": "rdflib",
                    "version": "7.6.0",
                    "source": {"registry": "https://pypi.org/simple"},
                },
                {
                    "name": "measurement",
                    "metadata": {"requires-dist": [{"name": "rdflib-turbo", "path": str(wheel)}]},
                },
            ]
        }
    return locks, receipts


def test_only_verified_sdk_artifact_identity_may_differ(tmp_path):
    locks, receipts = pair(tmp_path)
    before = copy.deepcopy(locks)
    verify_runtime_pair(locks, receipts, "0.2.0a61")
    assert locks == before


def test_unrelated_registry_and_sdk_dependency_drift_fail(tmp_path):
    locks, receipts = pair(tmp_path)
    for change in ("registry", "sdk-dependency", "extra-sdk"):
        changed = copy.deepcopy(locks)
        if change == "registry":
            changed["head"]["package"][1]["version"] = "7.7.0"
        elif change == "sdk-dependency":
            changed["head"]["package"][0]["dependencies"].append({"name": "unexpected"})
        else:
            changed["head"]["package"].append(copy.deepcopy(changed["head"]["package"][0]))
        with pytest.raises(ValueError):
            verify_runtime_pair(changed, receipts, "0.2.0a61")


def test_changed_original_wheel_cannot_reuse_its_receipt(tmp_path):
    locks, receipts = pair(tmp_path)
    Path(receipts["head"]["sdk"]).write_bytes(b"changed")
    with pytest.raises(ValueError, match="checksum"):
        verify_runtime_pair(locks, receipts, "0.2.0a61")


def test_locked_model_owners_are_unique_and_exact():
    row = {
        "name": "model",
        "version": "1.2.3",
        "checksum": "a" * 64,
        "source": "registry+https://github.com/rust-lang/crates.io-index",
    }
    verify_locked_cohort({"package": [row]}, {"model": "1.2.3"})
    for rows in ([row, row], [dict(row, version="1.2.4")], [dict(row, source="git+unreviewed")]):
        with pytest.raises(ValueError):
            verify_locked_cohort({"package": rows}, {"model": "1.2.3"})


def archive(tmp_path, entries):
    path = tmp_path / "source.tar.gz"
    with tarfile.open(path, "w:gz") as bundle:
        for name, data in entries:
            info = tarfile.TarInfo("sdk-1.0.0/" + name)
            info.size = len(data)
            bundle.addfile(info, io.BytesIO(data))
    return path


def test_source_archive_requires_every_runtime_file_and_rejects_extras(tmp_path):
    expected = {"src/lib.rs": b"pub fn run() {}", "README.md": b"source"}
    good = archive(tmp_path, [*expected.items(), ("PKG-INFO", b"metadata")])
    assert verify_archive_payload(good, "sdk-1.0.0", expected)["src/lib.rs"]
    for entries in (
        [("README.md", b"source")],
        [*expected.items(), ("injected.py", b"bad")],
        [*expected.items(), ("src/lib.rs", b"changed")],
        [("../escape", b"bad")],
    ):
        with pytest.raises(ValueError):
            verify_archive_payload(archive(tmp_path, entries), "sdk-1.0.0", expected)


def test_packager_normalization_cannot_change_dependency_semantics(tmp_path):
    original = b'[package]\nname="sdk"\nversion="1.0.0"\n[dependencies]\nmodel="=1.2.3"\n'
    normalized = original.replace(b"[dependencies]", b'readme="README.md"\n[dependencies]')
    expected = {"Cargo.toml": original}
    verify_archive_payload(archive(tmp_path, [("Cargo.toml", normalized)]), "sdk-1.0.0", expected)
    with pytest.raises(ValueError, match="manifest"):
        verify_archive_payload(
            archive(tmp_path, [("Cargo.toml", normalized.replace(b"1.2.3", b"1.2.4"))]),
            "sdk-1.0.0",
            expected,
        )
