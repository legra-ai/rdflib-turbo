"""Original, immutable provider inputs for the exact foundation acceptance pair."""

import io
import json
import posixpath
import shutil
import subprocess
import tarfile
import tomllib
from pathlib import Path
from urllib.request import urlopen

from comparison_identity import derive
from comparison_source import sha, verify_tree
from foundation_cohort_inputs import verify_archive_payload, verify_locked_cohort

REPOSITORY = "legra-ai/rdflib-turbo"
PUBLIC_GIT = "https://github.com/legra-ai/rdflib-turbo.git"
BASE = "5425a0ee6c980ee0c6459c7524395bd99558a911"
HEAD = "9d86e898d74712308140c72e66ec862760f3cb3e"
PRODUCER = "e5cc8694b11cc2ecc4cd7ebd3abd3f54c114386e"
RUN = 48198038696
VERSION = "0.2.0a61"
ROOT = Path(__file__).resolve().parents[1]
COHORTS = {
    "base": {
        "datalog-structural-model": "3.2.2",
        "rdf-reasoning": "2.17.5",
        "rdf-structural-model": "0.7.1",
        "shacl-structural-model": "6.5.3",
        "iri-rfc3987": "0.3.9",
        "inference-engine": "0.1.0-alpha.14",
        "store-facade-model": "0.2.11",
    },
    "head": {
        "datalog-structural-model": "3.2.15",
        "rdf-reasoning": "2.18.0",
        "rdf-structural-model": "0.7.11",
        "shacl-structural-model": "6.5.11",
        "iri-rfc3987": "0.3.15",
        "inference-engine": "0.1.0-alpha.30",
        "store-facade-model": "0.2.21",
    },
}


def host_configuration(system, machine):
    profiles = {
        ("Linux", "x86_64"): {
            "target": "x86_64-unknown-linux-gnu",
            "artifact": "release-wheel-x86_64-unknown-linux-gnu",
            "wheel_tag": "manylinux_2_28_x86_64",
        },
        ("Darwin", "arm64"): {
            "target": "aarch64-apple-darwin",
            "artifact": "release-wheel-aarch64-apple-darwin",
            "wheel_tag": "macosx_11_0_arm64",
        },
    }
    if (system, machine) not in profiles:
        raise ValueError("No exact original artifact profile for this measurement host")
    return profiles[(system, machine)]


def run(arguments, cwd=None, log=None):
    if log is None:
        return subprocess.check_output(list(map(str, arguments)), cwd=cwd, text=True)
    with log.open("w") as stream:
        subprocess.run(
            list(map(str, arguments)), cwd=cwd, stdout=stream, stderr=subprocess.STDOUT, check=True
        )
    return None


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n")


def verify_run(record):
    """A different run, fork, source, or unsuccessful producer is inadmissible."""
    expected = {
        "id": RUN,
        "head_sha": HEAD,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
    }
    if any(record.get(key) != value for key, value in expected.items()) or any(
        record.get(key, {}).get("full_name") != REPOSITORY
        for key in ("repository", "head_repository")
    ):
        raise ValueError("Original CI run differs from the exact successful source authority")


def git_payload(checkout):
    # bounded: one of the two fixed repository snapshots, never caller graph data.
    data = subprocess.check_output(["git", "archive", "--format=tar", "HEAD"], cwd=checkout)
    with tarfile.open(fileobj=io.BytesIO(data)) as bundle:
        members = {entry.name: entry for entry in bundle}
        result = {}
        for name, entry in members.items():
            if entry.isdir():
                continue
            seen = set()
            while entry.issym():
                if entry.name in seen:
                    raise ValueError("Cyclic source-authority link")
                seen.add(entry.name)
                target = posixpath.normpath(
                    posixpath.join(posixpath.dirname(entry.name), entry.linkname)
                )
                entry = members[target]
            if not entry.isfile():
                raise ValueError("Unexpected source-authority member type")
            result[name] = bundle.extractfile(entry).read()
        return result


def checkout(commit, destination):
    run(["gh", "api", f"repos/{REPOSITORY}/commits/{commit}"])
    run(["git", "clone", "--shared", "--no-checkout", ROOT, destination])
    run(["git", "fetch", PUBLIC_GIT, commit], destination)
    run(["git", "checkout", "--detach", commit], destination)
    if run(["git", "rev-parse", "HEAD"], destination).strip() != commit:
        raise ValueError("Immutable source checkout differs")


def download(entry, destination):
    if Path(entry["filename"]).name != entry["filename"]:
        raise ValueError("Unsafe original registry filename")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with urlopen(entry["url"]) as response, destination.open("wb") as stream:
        shutil.copyfileobj(response, stream)
    if (
        destination.stat().st_size != entry["size"]
        or sha(destination) != entry["digests"]["sha256"]
    ):
        raise ValueError("Original registry artifact checksum or size mismatch")


def original_models(source, metadata, cohort, output):
    lock = tomllib.loads((source / "Cargo.lock").read_text())
    verify_locked_cohort(lock, cohort)
    entries = {entry["name"]: entry for entry in lock["package"] if entry["name"] in cohort}
    nodes = {node["id"] for node in metadata["resolve"]["nodes"]}
    result = {}
    for name, version in cohort.items():
        selected = [p for p in metadata["packages"] if p["name"] == name]
        original = output / f"{name}-{version}.crate"
        original.parent.mkdir(parents=True, exist_ok=True)
        with urlopen(f"https://static.crates.io/crates/{name}/{name}-{version}.crate") as response:
            original.write_bytes(response.read())
        if sha(original) != entries[name]["checksum"]:
            raise ValueError(f"Original model archive checksum differs: {name}")
        compiled = False
        for package in selected:
            if package["version"] != version or package["source"] != entries[name]["source"]:
                raise ValueError(f"Resolved model differs from locked registry owner: {name}")
            compiled |= package["id"] in nodes
            cache = Path(package["manifest_path"]).resolve().parent
            if (
                cache.name != f"{name}-{version}"
                or cache.parents[1].name != "src"
                or cache.parents[2].name != "registry"
            ):
                raise ValueError("Model compilation source is not the original registry cache")
            verify_tree(cache, original, entries[name]["checksum"], cargo_marker=True)
        result[name] = {
            "package": entries[name],
            "archive": str(original),
            "sha256": sha(original),
            "resolved": compiled,
        }
    return result


def source_authority(arm, archive, checkout_path, output, target):
    prefix = f"rdflib_turbo-{VERSION}"
    payload = verify_archive_payload(archive, prefix, git_payload(checkout_path))
    extracted = output / "work" / (arm + "-extracted")
    extracted.mkdir()
    with tarfile.open(archive) as bundle:
        bundle.extractall(extracted, filter="data")
    source = extracted / prefix
    verify_tree(source, archive, sha(archive))
    project = tomllib.loads((source / "pyproject.toml").read_text())
    if (
        project["tool"]["maturin"]["profile"] != "release"
        or not project["tool"]["maturin"]["locked"]
    ):
        raise ValueError("Expected the original locked release profile")
    metadata_path = output / "authority" / (arm + "-cargo-metadata.json")
    with metadata_path.open("w") as stream:
        subprocess.run(
            [
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                target,
                "--features",
                ",".join(project["tool"]["maturin"]["features"]),
            ],
            cwd=source,
            stdout=stream,
            check=True,
        )
    metadata = json.loads(metadata_path.read_text())
    identity = derive(source, metadata)
    models = original_models(source, metadata, COHORTS[arm], output / "originals" / "models" / arm)
    verify_tree(source, archive, sha(archive))
    result = {
        "checkout": str(checkout_path),
        "revision": run(["git", "rev-parse", "HEAD"], checkout_path).strip(),
        "archive": str(archive),
        "archive_sha256": sha(archive),
        "archive_payload": payload,
        "source": str(source),
        "metadata_sha256": sha(metadata_path),
        "expected_identity": identity,
        "models": models,
    }
    write_json(output / "authority" / (arm + "-source.json"), result)
    return result


def prepare(output, host):
    """Retain and authenticate original artifacts; never build or publish replacements."""
    original = output / "originals"
    original.mkdir()
    # The controller has already retained its initial host snapshot here.
    (output / "authority").mkdir(exist_ok=True)
    (output / "work").mkdir()
    record = json.loads(run(["gh", "api", f"repos/{REPOSITORY}/actions/runs/{RUN}"]))
    verify_run(record)
    write_json(output / "authority" / "producer-run.json", record)
    for name, folder in [
        ("release-sdist", "head-source"),
        (host["artifact"], "head-wheel"),
        ("candidate-facade-evidence", "peers"),
    ]:
        run(
            [
                "gh",
                "run",
                "download",
                RUN,
                "--repo",
                REPOSITORY,
                "--name",
                name,
                "--dir",
                original / folder,
            ]
        )
    wheels = list((original / "head-wheel").glob("*.whl"))
    archives = list((original / "head-source").glob("*.tar.gz"))
    if (
        len(wheels) != 1
        or len(archives) != 1
        or wheels[0].name != f"rdflib_turbo-{VERSION}-cp311-abi3-{host['wheel_tag']}.whl"
    ):
        raise ValueError("Expected one exact original host provider wheel and source")
    registry = json.load(urlopen(f"https://pypi.org/pypi/rdflib-turbo/{VERSION}/json"))
    base_files = {}
    for name in (wheels[0].name, archives[0].name):
        selected = [row for row in registry["urls"] if row["filename"] == name]
        if len(selected) != 1:
            raise ValueError("Expected the matching original registry platform artifact")
        destination = original / "base" / name
        download(selected[0], destination)
        base_files[name] = destination
    write_json(output / "authority" / "registry.json", registry)
    clones = {}
    for arm, commit in (("base", BASE), ("head", PRODUCER)):
        clones[arm] = output / "work" / (arm + "-source")
        checkout(commit, clones[arm])
    run(["git", "fetch", PUBLIC_GIT, HEAD], clones["head"])
    if run(["git", "rev-parse", PRODUCER + "^{tree}"], clones["head"]) != run(
        ["git", "rev-parse", HEAD + "^{tree}"], clones["head"]
    ):
        raise ValueError("Original CI merge source differs from the reviewed provider tree")
    sources = {
        "base": source_authority(
            "base", base_files[archives[0].name], clones["base"], output, host["target"]
        ),
        "head": source_authority("head", archives[0], clones["head"], output, host["target"]),
    }
    environment = output / "authority" / "verified-peer-environment.txt"
    run(
        [
            "uv",
            "run",
            "--no-project",
            "--python",
            "3.13.18",
            "python",
            "-B",
            "scripts/ci_facade.py",
            "consume",
            "--input",
            original / "peers",
            "--environment-file",
            environment,
        ],
        clones["head"],
        output / "authority" / "peer-consumption.log",
    )
    values = dict(line.split("=", 1) for line in environment.read_text().splitlines())
    result = {
        "sources": sources,
        "peers": values,
        "wheels": {"base": str(base_files[wheels[0].name]), "head": str(wheels[0])},
    }
    write_json(output / "authority" / "original-inputs.json", result)
    return result
