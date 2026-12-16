"""Retain original artifacts for the separately declared upgrade comparison.

Source authentication precedes native installation and measurement. No provider
archive or wheel is rebuilt, and this stage does not claim native attestation.
"""

import argparse
import json
import platform
import re
import subprocess
import tarfile
import tomllib
from pathlib import Path
from urllib.request import urlopen

from comparison_identity import derive
from comparison_source import sha, verify_tree
from foundation_cohort_artifacts import (
    ROOT,
    download,
    git_payload,
    host_configuration,
    original_models,
    run,
    write_json,
)
from foundation_cohort_inputs import verify_archive_payload
from foundation_upgrade_facade import prepare as comparison_facade
from foundation_upgrade_inputs import CASE

REPOSITORY = "legra-ai/rdflib-turbo"


def artifact_name(arm, kind, host, *, case=CASE):
    if arm not in case.versions or kind not in {"source", "wheel"}:
        raise ValueError("Expected a declared artifact role and kind")
    stem = f"rdflib_turbo-{case.versions[arm]}"
    return stem + (".tar.gz" if kind == "source" else f"-cp311-abi3-{host['wheel_tag']}.whl")


def registry_entry(record, arm, kind, host, *, case=CASE):
    if record["info"]["version"] != case.versions[arm]:
        raise ValueError("Registry metadata differs from the declared provider version")
    name = artifact_name(arm, kind, host, case=case)
    selected = [row for row in record["urls"] if row["filename"] == name]
    expected_kind = "sdist" if kind == "source" else "bdist_wheel"
    if len(selected) != 1 or selected[0]["packagetype"] != expected_kind:
        raise ValueError("Expected one exact original registry artifact for this host")
    return selected[0]


def bind_producer(checkout, bundle, *, case=CASE):
    record = json.loads((bundle / "candidate-inputs.json").read_text())
    owner = record.get("provider_input")
    revision = owner.get("revision") if isinstance(owner, dict) else None
    if not isinstance(revision, str) or re.fullmatch(r"[0-9a-f]{40}", revision) is None:
        raise ValueError("Original CI receipt requires an immutable producer revision")
    run(
        [
            "git",
            "-C",
            checkout,
            "fetch",
            "--no-tags",
            f"https://github.com/{REPOSITORY}.git",
            revision,
        ]
    )
    reviewed_tree = run(["git", "-C", checkout, "rev-parse", case.head + "^{tree}"]).strip()
    producer_tree = run(["git", "-C", checkout, "rev-parse", revision + "^{tree}"]).strip()
    if producer_tree != reviewed_tree:
        raise ValueError("Original CI producer tree differs from the reviewed source tree")
    run(["git", "-C", checkout, "checkout", "--detach", revision])
    if run(["git", "-C", checkout, "rev-parse", "HEAD"]).strip() != revision:
        raise ValueError("Original source checkout differs from its CI producer revision")
    return revision


def source_authority(arm, archive, checkout, output, host, *, case=CASE):
    prefix = f"rdflib_turbo-{case.versions[arm]}"
    payload = verify_archive_payload(archive, prefix, git_payload(checkout))
    extracted = output / "work" / (arm + "-extracted")
    extracted.mkdir()
    with tarfile.open(archive) as bundle:
        bundle.extractall(extracted, filter="data")
    source = extracted / prefix
    verify_tree(source, archive, sha(archive))
    project = tomllib.loads((source / "pyproject.toml").read_text())
    maturin = project["tool"]["maturin"]
    if (
        project["project"]["version"] != case.versions[arm]
        or maturin["profile"] != "release"
        or not maturin["locked"]
    ):
        raise ValueError("Expected the declared version and original locked release profile")
    metadata_path = output / "authority" / f"{arm}-cargo-metadata.json"
    with metadata_path.open("w") as stream:
        subprocess.run(
            [
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                host["target"],
                "--features",
                ",".join(maturin["features"]),
            ],
            cwd=source,
            stdout=stream,
            check=True,
        )
    metadata = json.loads(metadata_path.read_text())
    identity = derive(source, metadata)
    models = original_models(
        source, metadata, case.cohorts[arm], output / "originals" / "models" / arm
    )
    verify_tree(source, archive, sha(archive))
    result = {
        "revision": run(["git", "-C", checkout, "rev-parse", "HEAD"]).strip(),
        "reviewed_revision": case.base if arm == "base" else case.head,
        "version": case.versions[arm],
        "checkout": str(checkout),
        "source": str(source),
        "archive": str(archive),
        "archive_sha256": sha(archive),
        "archive_payload": payload,
        "metadata_sha256": sha(metadata_path),
        "expected_identity": identity,
        "models": models,
    }
    write_json(output / "authority" / f"{arm}-source.json", result)
    return result


def prepare(output, host, *, case=CASE, peer_preparer=comparison_facade):
    record = json.loads(run(["gh", "api", f"repos/{REPOSITORY}/actions/runs/{case.run}"]))
    case.verify_run(record)
    original = output / "originals"
    original.mkdir(parents=True)
    (output / "work").mkdir()
    # The measurement owner may already have retained its host snapshot here.
    (output / "authority").mkdir(exist_ok=True)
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
                case.run,
                "--repo",
                REPOSITORY,
                "--name",
                name,
                "--dir",
                original / folder,
            ]
        )
    head_files = {}
    for kind, folder, suffix in [
        ("source", "head-source", "*.tar.gz"),
        ("wheel", "head-wheel", "*.whl"),
    ]:
        files = list((original / folder).glob(suffix))
        if len(files) != 1 or files[0].name != artifact_name("head", kind, host, case=case):
            raise ValueError("Expected exactly the original candidate source and host wheel")
        head_files[kind] = files[0]
    with urlopen(f"https://pypi.org/pypi/rdflib-turbo/{case.versions['base']}/json") as response:
        registry = json.load(response)
    write_json(output / "authority" / "base-registry.json", registry)
    base_files = {}
    for kind in ("source", "wheel"):
        entry = registry_entry(registry, "base", kind, host, case=case)
        destination = original / "base" / entry["filename"]
        download(entry, destination)
        base_files[kind] = destination
    sources, clones = {}, {}
    for arm, revision, files in [("base", case.base, base_files), ("head", case.head, head_files)]:
        checkout = output / "work" / f"{arm}-source"
        run(["git", "clone", "--shared", "--no-checkout", ROOT, checkout])
        run(["git", "-C", checkout, "checkout", "--detach", revision])
        if run(["git", "-C", checkout, "rev-parse", "HEAD"]).strip() != revision:
            raise ValueError("Source snapshot differs from the declared immutable revision")
        if arm == "head":
            bind_producer(checkout, original / "peers", case=case)
        clones[arm] = checkout
        sources[arm] = source_authority(arm, files["source"], checkout, output, host, case=case)
    case.verify_models(
        {
            arm: tomllib.loads((Path(source["source"]) / "Cargo.lock").read_text())
            for arm, source in sources.items()
        }
    )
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
        cwd=clones["head"],
        log=output / "authority" / "peer-consumption.log",
    )
    ci_peers = dict(line.split("=", 1) for line in environment.read_text().splitlines())
    peers = {
        **ci_peers,
        **peer_preparer(original / "peers", clones["head"].parent / "pyshacl-turbo", output),
    }
    result = {
        "sources": sources,
        "ci_peers": ci_peers,
        "peers": peers,
        "wheels": {"base": str(base_files["wheel"]), "head": str(head_files["wheel"])},
        "native_attestation": "PENDING",
        "performance": "NOT_MEASURED",
    }
    write_json(output / "authority" / "original-inputs.json", result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists():
        raise ValueError("Original comparison inputs require a fresh output namespace")
    host = host_configuration(platform.system(), platform.machine())
    prepare(args.output.resolve(), host)


if __name__ == "__main__":
    main()
