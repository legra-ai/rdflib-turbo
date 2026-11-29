"""Test the same stable-ABI wheel on every supported isolated interpreter."""

import argparse
import hashlib
import importlib
import importlib.util
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from email.parser import Parser
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def facade_checker():
    """Load only verifier tooling; runtime package imports remain isolated."""
    spec = importlib.util.spec_from_file_location(
        "wheel_facade_checker", Path(__file__).with_name("native_coverage.py")
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def require_facade_wheel(wheel):
    """Source ownership requires an explicit pure facade artifact, never a fallback."""
    if wheel is None or not Path(wheel).is_file():
        raise ValueError("Wheel verification requires an existing pure SHACL facade wheel")
    wheel = Path(wheel).resolve()
    verify_metadata(wheel)
    name = wheel_metadata(wheel).get("Name", "")
    if re.sub(r"[-_.]+", "-", name.lower()) != "pyshacl-turbo":
        raise ValueError("The facade wheel must identify pyshacl-turbo")
    facade_checker().facade_payload(wheel)
    return wheel


def reasoning_checker():
    spec = importlib.util.spec_from_file_location(
        "wheel_reasoning_checker", Path(__file__).with_name("pure_companion.py")
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def yaml_checker():
    spec = importlib.util.spec_from_file_location(
        "wheel_yaml_checker", Path(__file__).with_name("yaml_test_inputs.py")
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def require_owlrl_wheel(wheel):
    if wheel is None or not Path(wheel).is_file():
        raise ValueError("Wheel verification requires the original pure OWL companion wheel")
    wheel = Path(wheel).resolve(strict=True)
    verify_metadata(wheel)
    reasoning_checker().wheel_payload(wheel)
    return wheel


def wheel_metadata(wheel):
    """Require one unambiguous distribution metadata record."""
    with ZipFile(wheel) as archive:
        members = [name for name in archive.namelist() if name.endswith(".dist-info/METADATA")]
        if len(members) != 1:
            raise ValueError("Expected exactly one wheel METADATA file")
        return Parser().parsestr(archive.read(members[0]).decode())


def verify_metadata(wheel):
    """Source overrides are test configuration, never public Git requirements."""
    metadata = wheel_metadata(wheel)
    if any("git+" in value.lower() for value in metadata.get_all("Requires-Dist", [])):
        raise ValueError("Wheel Requires-Dist must not contain a Git source")


def supported_python_versions():
    # Only the normal driver needs sibling policy; the -I payload verifier does not.
    from release_packages import CPYTHON_VERSIONS

    return CPYTHON_VERSIONS


def selected_versions(versions=None):
    supported = supported_python_versions()
    if versions is None:
        return supported
    versions = tuple(versions)
    if not versions or versions != tuple(version for version in supported if version in versions):
        raise ValueError("Expected distinct supported CPython versions in policy order")
    return versions


def select_wheels(directory, version, *, versions=None):
    wheels = sorted(directory.glob("*.whl"))
    if len(wheels) != 1 or not wheels[0].name.startswith(f"rdflib_turbo-{version}-cp311-abi3-"):
        raise ValueError("Expected exactly one Python 3.11 stable-ABI wheel for one platform")
    if not wheels[0].is_file():
        raise ValueError("Every wheel must be a regular file")
    return dict.fromkeys(selected_versions(versions), wheels[0])


def verify_licenses(wheel):
    with ZipFile(wheel) as archive:
        members = archive.namelist()
        for name in ("LICENSE-APACHE", "LICENSE-LEVELDB", "LICENSE-LZ4"):
            relative = f"vendor/oxrocksdb-sys-0.5.13-notices/{name}"
            matches = [member for member in members if member.endswith(f"/licenses/{relative}")]
            if len(matches) != 1:
                raise RuntimeError(f"Wheel is missing bundled native license: {relative}")
            if archive.read(matches[0]) != (ROOT / relative).read_bytes():
                raise RuntimeError(f"Bundled native license changed: {relative}")


def verify_loaded_package(wheel, python, environment):
    if sys.implementation.name != "cpython" or sys.version_info[:2] != tuple(
        map(int, python.split("."))
    ):
        raise RuntimeError(f"Wrong interpreter for wheel: expected CPython {python}")
    package = importlib.import_module("rdflib_turbo")
    native = importlib.import_module("rdflib_turbo._native")
    directory = Path(package.__file__).resolve().parent
    loaded = Path(native.__file__).resolve()
    if not directory.is_relative_to(environment.resolve()) or loaded.parent != directory:
        raise RuntimeError(
            "Loaded wheel package or native extension is outside the isolated environment"
        )
    with ZipFile(wheel) as archive:
        expected = {}
        for name in archive.namelist():
            if name.startswith("rdflib_turbo/") and name.endswith((".py", ".so", ".pyd")):
                with archive.open(name) as source:
                    expected[name] = hashlib.file_digest(source, "sha256").hexdigest()
    actual = {}
    for path in directory.rglob("*"):
        if path.is_file() and path.suffix in (".py", ".so", ".pyd"):
            with path.open("rb") as source:
                actual["rdflib_turbo/" + path.relative_to(directory).as_posix()] = (
                    hashlib.file_digest(source, "sha256").hexdigest()
                )
    if actual != expected:
        raise RuntimeError("Installed wheel payload differs from the tested archive")
    native_members = [name for name in expected if name.endswith((".so", ".pyd"))]
    if native_members != ["rdflib_turbo/" + loaded.name]:
        raise RuntimeError("Loaded native extension differs from the wheel payload")
    print(f"Verified CPython {python} and every installed wheel source/native hash", flush=True)


ALIAS_FILES = ("rdflib_turbo_alias.py", "rdflib_turbo_alias.pth")
ALIAS_PROBE = (
    "import sys, rdflib, rdflib.graph, rdflib_turbo; "
    "print(getattr(rdflib, '__turbo__', False), type(rdflib.Graph()) is rdflib_turbo.Graph, "
    "type(rdflib.Dataset()) is rdflib_turbo.Dataset, "
    "isinstance(rdflib.graph.Graph(), rdflib.Graph), rdflib.__version__)"
)
PIPELINE_PROBE = "\n".join(
    (
        "import rdflib, owlrl, pyshacl",
        "PREFIXES = '@prefix ex: <urn:ex:> . @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . '",
        "SHACL = '@prefix sh: <http://www.w3.org/ns/shacl#> . '",
        "data = rdflib.Graph().parse(format='turtle', data=PREFIXES + 'ex:Person rdfs:subClassOf "
        'ex:Agent . ex:alice a ex:Person . ex:bob a ex:Agent ; ex:name "Bob" .\')',
        "shapes = rdflib.Graph().parse(format='turtle', data=PREFIXES + SHACL + 'ex:S a sh:NodeShape ; "
        "sh:targetClass ex:Agent ; sh:property [ sh:path ex:name ; sh:minCount 1 ] .')",
        "owlrl.DeductiveClosure(owlrl.RDFS_Semantics).expand(data)",
        "conforms, report, _ = pyshacl.validate(data, shacl_graph=shapes)",
        "focus = rdflib.URIRef('http://www.w3.org/ns/shacl#focusNode')",
        "print(type(data).__module__, conforms, sorted(map(str, report.objects(None, focus))))",
    )
)


def verify_import_alias(wheel):
    """ADR 0081: beside the real rdflib, the .pth serves the overlay and both switches stop it."""
    package = Path(importlib.import_module("rdflib_turbo").__file__).resolve().parent
    with ZipFile(wheel) as archive:
        for name in ALIAS_FILES:
            if archive.read(name) != (package.parent / name).read_bytes():
                raise RuntimeError(f"Installed {name} differs from the tested archive")
    clean = {k: v for k, v in os.environ.items() if not k.endswith("TURBO_ALIAS")}
    cases = (
        ({}, "True True True True"),
        ({"RDFLIB_TURBO_ALIAS": "0"}, "False False False True"),
        ({"TURBO_ALIAS": "off"}, "False False False True"),
    )
    for switch, expected in cases:
        result = subprocess.run(
            [sys.executable, "-I", "-c", ALIAS_PROBE],
            env={**clean, **switch},
            capture_output=True,
            text=True,
            check=True,
        )
        observed = result.stdout.strip()
        if not observed.startswith(expected + " 7."):
            raise RuntimeError(f"Import alias with {switch or 'no switch'}: {observed!r}")
    for first_import in (
        "from rdflib_turbo import Graph, Dataset",
        "from rdflib_turbo.graph import Graph",
        "from rdflib_turbo.store import Store, Transaction",
    ):
        result = subprocess.run(
            [sys.executable, "-I", "-c", first_import + "\n" + ALIAS_PROBE],
            env=clean,
            capture_output=True,
            text=True,
            check=True,
        )
        if not result.stdout.strip().startswith("True True True True 7."):
            raise RuntimeError(f"Native-first import {first_import!r}: {result.stdout!r}")
    scripts = Path(sys.executable).parent
    outputs = set()
    for command, switch in (
        ("rdfpipe", {}),
        ("rdfpipe", {"TURBO_ALIAS": "0"}),
        ("rdfpipe-turbo", {"TURBO_ALIAS": "0"}),
    ):
        executable = scripts / (command + (".exe" if os.name == "nt" else ""))
        result = subprocess.run(
            [str(executable), "--input-format", "turtle", "--output-format", "nt", "-"],
            input="<urn:s> <urn:p> 1 .\n",
            env={**clean, **switch},
            capture_output=True,
            text=True,
            check=True,
        )
        outputs.add(result.stdout.strip())
    if outputs != {'<urn:s> <urn:p> "1"^^<http://www.w3.org/2001/XMLSchema#integer> .'}:
        raise RuntimeError(f"rdfpipe commands disagree: {sorted(outputs)!r}")
    # Libraries that import rdflib themselves (the installed OWL-RL and pySHACL) get the
    # overlay too; the pipeline result must not depend on the switch.
    pipelines = {}
    for name, switch in (("on", {}), ("off", {"RDFLIB_TURBO_ALIAS": "0"})):
        result = subprocess.run(
            [sys.executable, "-I", "-W", "ignore", "-c", PIPELINE_PROBE],
            env={**clean, **switch},
            capture_output=True,
            text=True,
            check=True,
        )
        pipelines[name] = result.stdout.strip()
    expected = "False ['urn:ex:alice']"
    if pipelines != {"on": "rdflib_turbo.graph " + expected, "off": "rdflib.graph " + expected}:
        raise RuntimeError(f"RDFLib, OWL-RL and pySHACL depend on the alias: {pipelines!r}")
    print("Verified the rdflib import alias on, both switches off, and its commands", flush=True)


def test_installed_wheel(wheel, version, shacl_wheel, owlrl_wheel, yaml_authority):
    yaml_inputs = yaml_checker().verify(ROOT, yaml_authority)
    yaml_wheel = yaml_inputs["wheel"]
    shacl_wheel = require_facade_wheel(shacl_wheel)
    owlrl_wheel = require_owlrl_wheel(owlrl_wheel)
    wheel = Path(wheel).resolve()
    verify_metadata(wheel)
    major, minor = map(int, version.split("."))
    python_range = f">={version},<{major}.{minor + 1}"
    verify_licenses(wheel)
    with tempfile.TemporaryDirectory() as directory:
        project = Path(directory) / "project"
        dependencies = Path(directory) / "requirements.lock"
        commands = [
            [
                "uv",
                "export",
                "--project",
                str(ROOT),
                "--locked",
                "--group",
                "coverage",
                "--no-dev",
                "--no-emit-project",
                "--no-emit-package",
                "pyshacl-turbo",
                "--no-emit-package",
                "owlrl-turbo",
                "--no-hashes",
                "--output-file",
                str(dependencies),
            ],
            [
                "uv",
                "init",
                "--bare",
                "--no-workspace",
                "--vcs",
                "none",
                "--python",
                python_range,
                str(project),
            ],
            ["uv", "python", "pin", "--project", str(project), version],
            [
                "uv",
                "add",
                "--project",
                str(project),
                "--no-sync",
                "--requirements",
                str(dependencies),
            ],
            [
                "uv",
                "add",
                "--project",
                str(project),
                "--extra",
                "test",
                "--no-sync",
                facade_checker().facade_reference_requirement(shacl_wheel),
                str(wheel),
                str(shacl_wheel),
                str(owlrl_wheel),
                str(yaml_wheel),
            ],
            [
                "uv",
                "sync",
                "--project",
                str(project),
                "--locked",
                "--no-build",
            ],
            [
                "uv",
                "run",
                "--project",
                str(project),
                "--locked",
                "--no-sync",
                "python",
                "-I",
                str(Path(__file__).resolve()),
                "--verify-loaded",
                str(wheel),
                version,
                str(project / ".venv"),
                str(shacl_wheel),
                str(owlrl_wheel),
                str(yaml_wheel),
            ],
            [
                "uv",
                "run",
                "--project",
                str(project),
                "--locked",
                "--no-sync",
                "python",
                "-I",
                "-m",
                "pytest",
                str(ROOT / "tests"),
                "-q",
                "--import-mode=importlib",
                "--cov=rdflib_turbo",
                "--cov=rdflib_turbo_alias",
                "--cov-branch",
                "--cov-fail-under=100",
            ],
        ]
        verification = next(command for command in commands if "--verify-loaded" in command)
        commands.append(verification)
        try:
            for command in commands:
                subprocess.run(command, cwd=directory, check=True)
        finally:
            if yaml_checker().verify(ROOT, yaml_authority) != yaml_inputs:
                raise RuntimeError("YAML dependency changed during wheel acceptance")


def prefetch_test_dependencies():
    spec = importlib.util.spec_from_file_location(
        "wheel_test_dependencies", Path(__file__).with_name("wheel_test_dependencies.py")
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.prepare(ROOT)


def test_matrix(wheels, shacl_wheel, owlrl_wheel, yaml_authority, *, versions=None):
    versions = selected_versions(versions)
    if set(wheels) != set(versions):
        raise ValueError("Wheel inventory must exactly match the requested interpreter cohort")
    prefetch_test_dependencies()
    for version in versions:
        test_installed_wheel(wheels[version], version, shacl_wheel, owlrl_wheel, yaml_authority)


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "--verify-loaded":
        if len(sys.argv) != 8:
            raise ValueError(
                "Expected --verify-loaded WHEEL PYTHON ENVIRONMENT SHACL_WHEEL OWLRL_WHEEL YAML_WHEEL"
            )
        verify_loaded_package(Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]))
        verify_import_alias(Path(sys.argv[2]))
        shacl_wheel = require_facade_wheel(Path(sys.argv[5]))
        facade_checker().verify_loaded_facade(shacl_wheel, Path(sys.argv[4]))
        reasoning_checker().verify_loaded(require_owlrl_wheel(Path(sys.argv[6])), Path(sys.argv[4]))
        yaml_checker().verify_loaded(Path(sys.argv[7]), Path(sys.argv[4]))
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--shacl-wheel", type=Path, required=True)
    parser.add_argument("--owlrl-wheel", type=Path, required=True)
    parser.add_argument("--yaml-authority", type=Path, required=True)
    parser.add_argument("--python-versions", nargs="+")
    args = parser.parse_args()
    shacl_wheel = require_facade_wheel(args.shacl_wheel)
    owlrl_wheel = require_owlrl_wheel(args.owlrl_wheel)
    project = tomllib.loads((ROOT / "pyproject.toml").read_text())
    versions = selected_versions(args.python_versions)
    wheels = select_wheels(ROOT / "dist", project["project"]["version"], versions=versions)
    test_matrix(wheels, shacl_wheel, owlrl_wheel, args.yaml_authority, versions=versions)


if __name__ == "__main__":
    main()
