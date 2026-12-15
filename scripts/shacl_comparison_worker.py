"""Run one cold SHACL measurement using installed original wheels and fixtures."""

import argparse
import hashlib
import importlib
import importlib.util
import json
import os
import sys
import time
from importlib.metadata import version
from pathlib import Path
from zipfile import ZipFile


def sha(data):
    return hashlib.sha256(data).hexdigest()


def verify_payload(name, root, wheel, expected_hash, prefix):
    root = root.resolve()
    if not root.is_relative_to(prefix.resolve()) or sha(wheel.read_bytes()) != expected_hash:
        raise ValueError(
            "Expected an unchanged original wheel installed inside the isolated runtime"
        )
    with ZipFile(wheel) as archive:
        expected = {
            path: sha(archive.read(path))
            for path in archive.namelist()
            if path.startswith(name + "/") and not path.endswith("/")
        }
    actual = {
        name + "/" + path.relative_to(root).as_posix(): sha(path.read_bytes())
        for path in root.rglob("*")
        if path.is_file() and "__pycache__" not in path.parts
    }
    if not expected or actual != expected:
        raise ValueError("Installed application payload differs from the original wheel")
    return actual


def attest(receipt):
    if any(
        os.environ.get(name) != "0"
        for name in (
            "TURBO_ALIAS",
            "RDFLIB_TURBO_ALIAS",
            "PYSHACL_TURBO_ALIAS",
            "OWLRL_TURBO_ALIAS",
        )
    ):
        raise ValueError("All reference aliases must be explicitly disabled")
    if not sys.flags.isolated or sys.version.split()[0] != "3.13.18":
        raise ValueError("Expected isolated Python3.13.18")
    if version("rdflib") != "7.6.0" or version("pyshacl") != "0.40.2":
        raise ValueError("Reference dependencies differ from the frozen fixtures")
    proof = {}
    for name, key in [("rdflib_turbo", "sdk"), ("pyshacl_turbo", "facade"), ("owlrl_turbo", "owl")]:
        module = importlib.import_module(name)
        payload = verify_payload(
            name,
            Path(module.__file__).parent,
            Path(receipt[key]),
            receipt[key + "_sha256"],
            Path(sys.prefix),
        )
        libraries = [path for path in payload if path.endswith((".so", ".pyd", ".dylib", ".dll"))]
        if len(libraries) != (1 if key == "sdk" else 0):
            raise ValueError("Expected the SDK as the sole native implementation")
        proof[name] = payload
    import pyshacl
    import pyshacl_turbo
    import rdflib
    from rdflib_turbo import _native

    if (
        rdflib.__name__ != "rdflib"
        or pyshacl.__name__ != "pyshacl"
        or pyshacl.validate is pyshacl_turbo.validate
    ):
        raise ValueError("Reference module was replaced by a turbo alias")
    native_path = Path(_native.__file__).resolve()
    expected_native = proof["rdflib_turbo"].get("rdflib_turbo/" + native_path.name)
    identity = receipt["expected_identity"]
    if (
        not native_path.is_relative_to(Path(sys.prefix).resolve())
        or sha(native_path.read_bytes()) != expected_native
        or _native.SHACL_ENGINE_FINGERPRINT != identity["engine_fingerprint"]
        or _native.SHACL_ENGINE_SOURCE != identity["engine_source"]
        or pyshacl_turbo._native.CompiledShapes is not _native.shacl.CompiledShapes
        or pyshacl_turbo._native.SHACL_ENGINE_FINGERPRINT != identity["engine_fingerprint"]
    ):
        raise ValueError("Installed facade/native engine identity differs from original evidence")
    return {
        "payload_sha256": {
            name: sha(json.dumps(payload, sort_keys=True).encode())
            for name, payload in proof.items()
        },
        "engine": identity,
        "native_path": str(native_path),
        "native_sha256": expected_native,
        "python": sys.version,
        "executable": sys.executable,
        "versions": {
            name: version(name)
            for name in (
                "rdflib-turbo",
                "pyshacl-turbo",
                "owlrl-turbo",
                "rdflib",
                "pyshacl",
                "pyoxigraph",
            )
        },
    }


def fixture_module(path, expected_hash):
    if sha(path.read_bytes()) != expected_hash:
        raise ValueError("Original benchmark fixture source changed")
    spec = importlib.util.spec_from_file_location("original_shacl_fixtures", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def peak_rss_bytes():
    """Normalize the kernel's peak RSS units on the supported measurement hosts."""
    if sys.platform not in ("darwin", "linux"):
        raise RuntimeError(f"Unsupported peak RSS units on {sys.platform}")
    import resource

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    return peak if sys.platform == "darwin" else peak * 1024


def timed_call(operation, oracle):
    wall, cpu = time.perf_counter_ns(), time.process_time_ns()
    result = operation()
    cpu_end, wall_end = time.process_time_ns(), time.perf_counter_ns()
    measured = {
        "wall_ns": wall_end - wall,
        "cpu_ns": cpu_end - cpu,
        "peak_bytes": peak_rss_bytes(),
    }
    oracle(result)
    return measured


def ordered_nt_input(graph):
    """Fix transport order outside timers without rewriting any RDF term bytes."""
    text = graph.serialize(format="nt")
    if not isinstance(text, str) or not text.endswith("\n"):
        raise ValueError("Expected newline-terminated N-Triples fixture input")
    # bounded: the closed fixture inventory has at most 29,002 input triples.
    # Split only LF: Unicode line separators can occur inside literal payloads.
    return "\n".join(sorted(text[:-1].split("\n"))) + "\n"


def require_input_identity(expected, text):
    if expected["input_sha256"] != sha(text.encode()):
        raise ValueError("Paired input bytes differ from the original reference oracle")


def execute(args):
    receipt = json.loads(args.receipt.read_text())
    before = attest(receipt)
    print(json.dumps({"stage": "start-attestation", **before}), flush=True)
    fixture = Path(receipt["fixture"])
    rules = fixture.parent.parent / "tests/fixtures/pipeline-shapes.ttl"
    if sha(rules.read_bytes()) != receipt["rules_fixture_sha256"]:
        raise ValueError("Original rules fixture changed")
    matrix = fixture_module(fixture, receipt["fixture_sha256"])
    case = matrix.make_case(args.kind, args.nodes, args.shapes)
    options = case["options"]
    data_text = ordered_nt_input(case["data"])
    input_sha256 = sha(data_text.encode())
    if args.phase == "oracle":
        result = matrix.pyshacl.validate(case["data"], shacl_graph=case["shapes"], **options)
        if not isinstance(result[0], bool):
            raise ValueError("Reference did not return a validation result")
        result[1].serialize(destination=args.oracle.with_suffix(".nt"), format="nt")
        args.oracle.write_text(
            json.dumps({"conforms": result[0], "text": result[2], "input_sha256": input_sha256})
        )
        if attest(receipt) != before:
            raise ValueError("Installed payload changed during reference oracle execution")
        print(json.dumps({"stage": "oracle", "case": case["name"], "complete": True}), flush=True)
        return
    import pyshacl_turbo as turbo
    from rdflib import Graph as ReferenceGraph
    from rdflib_turbo import Graph

    expected = json.loads(args.oracle.read_text())
    require_input_identity(expected, data_text)
    oracle_graph = ReferenceGraph().parse(args.oracle.with_suffix(".nt"), format="nt")
    expected_result = (expected["conforms"], oracle_graph, expected["text"])
    data = Graph().parse(data=data_text, format="nt")
    count = len(data)
    shapes = case["shapes"]
    compiled = (
        turbo.compile_shapes(shapes, advanced=options["advanced"])
        if args.phase == "prepared"
        else None
    )

    def oracle(result):
        if args.phase == "compile":
            result = result.validate(data, inference=options["inference"])
        matrix.require_same_report(expected_result, result, case["name"])
        if len(data) != count:
            raise ValueError("Validation mutated the caller-owned native graph")

    def operation():
        if args.phase == "compile":
            return turbo.compile_shapes(shapes, advanced=options["advanced"])
        if args.phase == "prepared":
            return compiled.validate(data, inference=options["inference"])
        if args.phase == "pipeline":
            source = Graph().parse(data=data_text, format="nt")
            return turbo.validate(source, shacl_graph=shapes, **options)
        return turbo.validate(data, shacl_graph=shapes, **options)

    measured = timed_call(operation, oracle)
    if (
        sha(fixture.read_bytes()) != receipt["fixture_sha256"]
        or sha(rules.read_bytes()) != receipt["rules_fixture_sha256"]
    ):
        raise ValueError("Original benchmark fixtures changed during measurement")
    if attest(receipt) != before:
        raise ValueError("Installed payload changed during measurement")
    print(json.dumps({"stage": "end-attestation", **before}), flush=True)
    print(
        json.dumps(
            {
                "stage": "measured",
                "case": case["name"],
                "phase": args.phase,
                "oracle": True,
                "input_sha256": input_sha256,
                **measured,
            }
        ),
        flush=True,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", required=True, type=Path)
    parser.add_argument(
        "--kind", required=True, choices=["shapes", "rdfs", "owlrl", "rules", "sparql-patterns"]
    )
    parser.add_argument("--nodes", required=True, type=int, choices=[1000, 10000])
    parser.add_argument("--shapes", required=True, type=int, choices=[1, 10, 100, 1000])
    parser.add_argument(
        "--phase", required=True, choices=["oracle", "compile", "prepared", "validate", "pipeline"]
    )
    parser.add_argument("--oracle", required=True, type=Path)
    execute(parser.parse_args())
