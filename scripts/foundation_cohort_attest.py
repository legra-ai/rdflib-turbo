"""Check original installed payloads and source-derived identity in a fresh child."""

import argparse
import hashlib
import importlib
import importlib.util
import json
import os
import sys
from importlib.metadata import version
from pathlib import Path


def attest(receipt_path, suite):
    if not sys.flags.isolated or sys.version.split()[0] != "3.13.18":
        raise ValueError("Expected isolated CPython3.13.18")
    if any(
        os.environ.get(name) != "0"
        for name in (
            "TURBO_ALIAS",
            "RDFLIB_TURBO_ALIAS",
            "PYSHACL_TURBO_ALIAS",
            "OWLRL_TURBO_ALIAS",
        )
    ):
        raise ValueError("Reference aliases must be explicitly disabled")
    if version("rdflib") != "7.6.0":
        raise ValueError("Reference RDFLib differs from the frozen cohort")
    spec = importlib.util.spec_from_file_location(
        "original_payload_check", Path(__file__).with_name("shacl_comparison_worker.py")
    )
    worker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(worker)
    receipt = json.loads(receipt_path.read_text())
    fields = [("rdflib_turbo", "sdk")]
    if suite == "shacl":
        fields += [("pyshacl_turbo", "facade"), ("owlrl_turbo", "owl")]
    payloads = {}
    for name, key in fields:
        module = importlib.import_module(name)
        payload = worker.verify_payload(
            name,
            Path(module.__file__).parent,
            Path(receipt[key]),
            receipt[key + "_sha256"],
            Path(sys.prefix),
        )
        libraries = [name for name in payload if name.endswith((".so", ".pyd", ".dll", ".dylib"))]
        if len(libraries) != (1 if key == "sdk" else 0):
            raise ValueError("Expected the provider as the sole native implementation")
        payloads[name] = hashlib.sha256(json.dumps(payload, sort_keys=True).encode()).hexdigest()
    native = importlib.import_module("rdflib_turbo._native")
    identity = receipt["expected_identity"]
    if (
        native.SHACL_ENGINE_SOURCE != identity["engine_source"]
        or native.SHACL_ENGINE_FINGERPRINT != identity["engine_fingerprint"]
    ):
        raise ValueError(
            "Original native provider differs from its independently derived source identity"
        )
    if suite == "shacl":
        facade = importlib.import_module("pyshacl_turbo")
        if facade._native.CompiledShapes is not native.shacl.CompiledShapes:
            raise ValueError("Facade uses a different native provider")
    return {
        "python": sys.version,
        "prefix": sys.prefix,
        "expected_identity": identity,
        "payload_sha256": payloads,
        "native_path": native.__file__,
        "native_sha256": hashlib.sha256(Path(native.__file__).read_bytes()).hexdigest(),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument("--suite", choices=["shacl", "nt"], required=True)
    args = parser.parse_args()
    print(json.dumps(attest(args.receipt, args.suite)))
