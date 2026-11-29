"""Authenticate an explicitly selected model-dependency comparison pair."""

import copy
import hashlib
import re
import tomllib
from pathlib import PurePosixPath

PAIRED_INPUTS = (
    "Cargo.lock",
    "uv.lock",
    "Cargo.toml",
    "pyproject.toml",
    "rust-toolchain.toml",
    ".cargo/config.toml",
)
MODELS = frozenset({"inference-engine", "rdf-structural-model", "shacl-structural-model"})
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def exact_pin(value):
    if not isinstance(value, str) and (
        not isinstance(value, dict)
        or any(k in value for k in ["git", "path", "branch", "rev", "tag", "registry", "workspace"])
    ):
        raise ValueError("Model comparison declarations must use the default registry")
    pin = value if isinstance(value, str) else value.get("version")
    if not isinstance(pin, str) or re.fullmatch(r"=\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", pin) is None:
        raise ValueError("Model comparisons require exact registry version pins")
    return pin[1:]


def manifest_paths(root):
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    paths = {"Cargo.toml"}
    for member in manifest["workspace"]["members"]:
        path = PurePosixPath(member)
        if path.is_absolute() or ".." in path.parts or any(c in member for c in "*?[]"):
            raise ValueError("Comparison requires explicit in-tree workspace members")
        paths.add(str(path / "Cargo.toml"))
    return sorted(paths)


def normalized_manifest(path):
    manifest = tomllib.loads(path.read_text())
    pins = {}
    for section in ["dependencies", "dev-dependencies", "build-dependencies"]:
        for name, value in manifest.get(section, {}).items():
            if name not in MODELS:
                continue
            pins.setdefault(name, set()).add(exact_pin(value))
            if isinstance(value, str):
                manifest[section][name] = "=MODEL_COMPARISON"
            else:
                value["version"] = "=MODEL_COMPARISON"
    return manifest, pins


def verify_paired_inputs(base, head, policy):
    """Retain strict default; audit only the three declared model changes on opt-in."""
    if policy not in {"identical", "model-update"}:
        raise ValueError("Unknown comparison dependency policy")
    inputs = {}
    for name in PAIRED_INPUTS:
        inputs[name] = {"base": digest(base / name), "head": digest(head / name)}
        if inputs[name]["base"] != inputs[name]["head"] and (
            policy == "identical" or name != "Cargo.lock"
        ):
            raise ValueError(f"Paired build settings/dependencies differ: {name}")
    evidence = {"policy": policy, "inputs": inputs, "changes": [], "manifests": {}}
    if policy == "identical":
        return evidence

    paths = manifest_paths(base)
    if paths != manifest_paths(head):
        raise ValueError("Workspace membership changed")
    declared = [{name: set() for name in MODELS} for _ in range(2)]
    for name in paths:
        before, before_pins = normalized_manifest(base / name)
        after, after_pins = normalized_manifest(head / name)
        if before != after:
            raise ValueError(f"Unrelated workspace manifest settings changed: {name}")
        evidence["manifests"][name] = {"base": digest(base / name), "head": digest(head / name)}
        for index, pins in enumerate([before_pins, after_pins]):
            for model, values in pins.items():
                declared[index][model].update(values)

    locks = [tomllib.loads((root / "Cargo.lock").read_text()) for root in [base, head]]
    normalized = copy.deepcopy(locks)
    for name in sorted(MODELS):
        rows = []
        for index, lock in enumerate(locks):
            found = [p for p in lock["package"] if p["name"] == name]
            if len(found) != 1:
                raise ValueError(f"Expected one locked model version: {name}")
            row = found[0]
            if (
                row.get("source") != REGISTRY
                or re.fullmatch(r"[0-9a-f]{64}", row.get("checksum", "")) is None
            ):
                raise ValueError(f"Expected original registry model checksum: {name}")
            if declared[index][name] != {row["version"]}:
                raise ValueError(f"Declared and locked model versions differ: {name}")
            rows.append(row)
            for package in normalized[index]["package"]:
                if package["name"] == name:
                    package["version"] = "MODEL_COMPARISON"
                    package["checksum"] = "MODEL_COMPARISON"
        if rows[0]["version"] == rows[1]["version"]:
            if rows[0] != rows[1]:
                raise ValueError(f"Same-version model metadata/checksum changed: {name}")
        else:
            if rows[0]["checksum"] == rows[1]["checksum"]:
                raise ValueError(f"Distinct versions must have distinct original checksums: {name}")
            evidence["changes"].append(
                {
                    "name": name,
                    **{
                        arm: {k: row[k] for k in ["version", "checksum"]}
                        for arm, row in zip(["base", "head"], rows, strict=True)
                    },
                }
            )
    if normalized[0] != normalized[1]:
        raise ValueError("Unrelated lockfile packages, dependencies or settings changed")
    if not evidence["changes"]:
        raise ValueError("Model-update comparison requires a declared version change")
    return evidence
