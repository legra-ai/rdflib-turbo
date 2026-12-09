"""Strict input checks for the separately scoped foundation acceptance pair."""

import copy
import hashlib
import re
import tarfile
import tomllib
from pathlib import Path

from comparison_source import archive_files, normalized_manifest

NORMALIZED_MANIFESTS = frozenset({"Cargo.toml", "crates/turbo-store/Cargo.toml"})
REQUIRED_PREFIXES = (
    "src/",
    "python/",
    "vendor/",
    "crates/",
    "build_support/",
    "tests/",
    "scripts/",
    ".github/",
)
REQUIRED_FILES = frozenset(
    {
        "Cargo.toml",
        "Cargo.lock",
        "pyproject.toml",
        "uv.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
    }
)


def normalized_runtime(lock, receipt, version):
    """Normalize only an independently hashed original provider wheel."""
    result = copy.deepcopy(lock)
    rows = [row for row in result["package"] if row["name"] == "rdflib-turbo"]
    if len(rows) != 1 or rows[0]["version"] != version:
        raise ValueError("Expected one exact provider owner")
    wheel = Path(receipt["sdk"])
    if hashlib.sha256(wheel.read_bytes()).hexdigest() != receipt["sdk_sha256"]:
        raise ValueError("Original provider wheel checksum differs from its receipt")
    row = rows[0]
    expected = [{"filename": wheel.name, "hash": "sha256:" + receipt["sdk_sha256"]}]
    if row["source"] != {"path": str(wheel)} or row["wheels"] != expected:
        raise ValueError("Locked provider wheel differs from original evidence")
    row["source"]["path"] = "@verified-original-provider"
    row["wheels"][0]["hash"] = "@verified-original-provider-hash"
    references = 0
    for package in result["package"]:
        for dependency in package.get("metadata", {}).get("requires-dist", []):
            if dependency["name"] == "rdflib-turbo" and "path" in dependency:
                if dependency["path"] != str(wheel):
                    raise ValueError("Provider requirement points outside the original artifact")
                dependency["path"] = "@verified-original-provider"
                references += 1
    if references != 1:
        raise ValueError("Expected one explicit provider artifact requirement")
    return result


def verify_runtime_pair(locks, receipts, version):
    """Reject every dependency or configuration difference beyond provider bytes."""
    if set(locks) != {"base", "head"} or set(receipts) != {"base", "head"}:
        raise ValueError("Expected exactly the base and head runtime roles")
    normalized = [
        normalized_runtime(locks[arm], receipts[arm], version) for arm in ("base", "head")
    ]
    if normalized[0] != normalized[1]:
        raise ValueError("Unrelated runtime dependencies or settings differ")


def verify_locked_cohort(lock, expected):
    """Require each selected shared owner exactly once with its registry checksum."""
    if not expected:
        raise ValueError("An explicit shared cohort is required")
    for name, version in expected.items():
        rows = [row for row in lock["package"] if row["name"] == name]
        if len(rows) != 1:
            raise ValueError(f"Expected one shared model identity: {name}")
        row = rows[0]
        if (
            row["version"] != version
            or row.get("source") != "registry+https://github.com/rust-lang/crates.io-index"
            or re.fullmatch(r"[0-9a-f]{64}", row.get("checksum", "")) is None
        ):
            raise ValueError(
                f"Shared model differs from the exact original registry cohort: {name}"
            )


def verify_archive_payload(archive, prefix, expected):
    """Authenticate every packaged source byte and every required original input."""
    inventory = archive_files(archive, prefix)
    if not expected or not inventory:
        raise ValueError("An empty source authority cannot establish a comparison")
    with tarfile.open(archive) as bundle:
        for name in inventory:
            if name not in expected:
                if name != "PKG-INFO":
                    raise ValueError(f"Unexpected generated source member: {name}")
                continue
            actual = bundle.extractfile(prefix + "/" + name).read()
            if actual == expected[name]:
                continue
            if name not in NORMALIZED_MANIFESTS:
                raise ValueError(f"Original source changed: {name}")
            normalized_manifest(
                tomllib.loads(expected[name].decode()), tomllib.loads(actual.decode())
            )
    missing = [
        name
        for name in expected
        if (name.startswith(REQUIRED_PREFIXES) or name in REQUIRED_FILES) and name not in inventory
    ]
    if missing:
        raise ValueError(f"Required source inputs are missing: {sorted(missing)}")
    return inventory
