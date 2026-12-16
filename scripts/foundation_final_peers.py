"""Retain current CI authority while selecting unchanged published benchmark peers."""

import json
import subprocess
from urllib.request import urlopen
from zipfile import ZipFile

from coverage_archive import freeze
from extract_source import extract
from foundation_cohort_artifacts import download, sha, write_json
from foundation_upgrade_facade import FACADE, verify_wheel
from owl_companion_inputs import verify as verify_owl
from pure_companion import verify_payload, wheel_metadata

CI_FACADE = {
    "revision": "29c523a828201bf1479a19425e5586023089474a",
    "archive": "originals/pyshacl_turbo-0.10.27.tar.gz",
    "archive_sha256": "6e4b460593f7923de59e3d7c5d0ed114dd4275d136e1ab6e6f817484680e0367",
    "version": "0.10.27",
}
CI_OWL = {
    "revision": "15f2a66e7c139fa33118fb6baa5d4f80e419505e",
    "archive": "owl-originals/owlrl_turbo-0.2.0a14.tar.gz",
    "archive_sha256": "5489a39e73611b87aa52dc3a7dc5349de78e24751abe0d6b559f52d32f390f48",
    "wheel": "owl-originals/owlrl_turbo-0.2.0a14-py3-none-any.whl",
    "wheel_sha256": "9742f3b61574634161bbb556c4a7daccb24142ec8f53fb82542be96d5e15d2f2",
}
OWL = {
    "version": "0.2.0a13",
    "archive_sha256": "e81649cf4201f3444ea2b196f5b431dd1b0da3595a2f82a0fb1eabf3389f3f9d",
    "wheel_sha256": "7c6ff6620c4cc6359f1d0c608d4fadfa8080d9163204d1184ee40b42386daf31",
}
OWL_EVIDENCE = {
    "artifact": 16957357734,
    "sha256": "159333c611c4be7c29f467a4209a12b8e14bf6e10c2ed692abfb59b87d3210c5",
    "revision": "02fbf504b8ee1a9ec5b6eb2197ec4a9b5aa58230",
}


def frozen_owl(output):
    """Reuse the original CI companion; its sdist is not the PyPI sdist."""
    archive = output / "originals/comparison-owl-evidence.zip"
    with archive.open("xb") as stream:
        subprocess.run(
            [
                "gh",
                "api",
                f"repos/legra-ai/rdflib-turbo/actions/artifacts/{OWL_EVIDENCE['artifact']}/zip",
            ],
            stdout=stream,
            check=True,
        )
    if sha(archive) != OWL_EVIDENCE["sha256"]:
        raise ValueError("Frozen OWL evidence archive changed")
    bundle = output / "originals/comparison-owl"
    with ZipFile(archive) as package:
        for name in (
            "owlrl-inputs.json",
            "owl-originals/owlrl_turbo-0.2.0a13.tar.gz",
            "owl-originals/owlrl_turbo-0.2.0a13-py3-none-any.whl",
        ):
            target = bundle / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(package.read("originals/peers/" + name))
    verified = verify_owl(
        bundle,
        {
            "repository": "https://github.com/legra-ai/owlrl-turbo",
            "revision": OWL_EVIDENCE["revision"],
        },
        OWL["version"],
    )
    if any(verified["record"][key] != OWL[key] for key in ("archive_sha256", "wheel_sha256")):
        raise ValueError("Frozen OWL original identities changed")
    metadata = wheel_metadata(verified["wheel"])
    providers = [
        value
        for value in metadata.get_all("Requires-Dist", [])
        if value.lower().startswith("rdflib-turbo")
    ]
    if providers != ["rdflib-turbo>=0.2.0a20"]:
        raise ValueError("Frozen OWL peer must admit both original providers unchanged")
    write_json(
        output / "authority/comparison-owlrl-turbo.json",
        {
            **OWL,
            **OWL_EVIDENCE,
            "kind": "retained-original-ci-companion",
        },
    )
    return verified["source"], verified["archive"], verified["wheel"]


def verify_ci_records(facade, owl):
    if any(facade.get(key) != value for key, value in CI_FACADE.items()) or any(
        owl.get(key) != value for key, value in CI_OWL.items()
    ):
        raise ValueError("Final comparison requires the exact current CI peer authority")


def registry_entry(record, project, identity, kind):
    suffix = ".tar.gz" if kind == "sdist" else "-py3-none-any.whl"
    filename = project.replace("-", "_") + "-" + identity["version"] + suffix
    key = "archive_sha256" if kind == "sdist" else "wheel_sha256"
    rows = [entry for entry in record["urls"] if entry["filename"] == filename]
    if (
        record["info"]["version"] != identity["version"]
        or len(rows) != 1
        or rows[0]["packagetype"] != kind
        or rows[0]["digests"]["sha256"] != identity[key]
    ):
        raise ValueError("Comparison requires the exact frozen original peer")
    return rows[0]


def published_peer(project, identity, output):
    with urlopen(f"https://pypi.org/pypi/{project}/{identity['version']}/json") as response:
        record = json.load(response)
    write_json(output / f"authority/comparison-{project}-registry.json", record)
    paths = {}
    for kind in ("sdist", "bdist_wheel"):
        entry = registry_entry(record, project, identity, kind)
        paths[kind] = output / "originals/comparison-peers" / entry["filename"]
        download(entry, paths[kind])
    source = output / "work/comparison-peers" / project
    source.parent.mkdir(parents=True, exist_ok=True)
    extract(paths["sdist"], source)
    authority = freeze(paths["sdist"], source, identity["archive_sha256"], project=project)
    if authority["version"] != identity["version"]:
        raise ValueError("Frozen source version differs from its original peer")
    if project == "pyshacl-turbo":
        verify_wheel(paths["bdist_wheel"], source, authority["files"])
    else:
        metadata = wheel_metadata(paths["bdist_wheel"])
        providers = [
            value
            for value in metadata.get_all("Requires-Dist", [])
            if value.lower().startswith("rdflib-turbo")
        ]
        if metadata["Version"] != identity["version"] or providers != ["rdflib-turbo>=0.2.0a20"]:
            raise ValueError("Frozen OWL peer must admit both original providers unchanged")
        verify_payload(source, paths["bdist_wheel"])
    write_json(output / f"authority/comparison-{project}.json", authority)
    return source, paths["sdist"], paths["bdist_wheel"]


def prepare(bundle, source, output):
    declaration = json.loads((bundle / "candidate-inputs.json").read_text())["declaration"]
    owl = json.loads((bundle / "owlrl-inputs.json").read_text())
    verify_ci_records(
        {**declaration, "revision": declaration["authority"]["revision"]},
        {**owl, "revision": owl["source"]["revision"]},
    )
    freeze(
        bundle / declaration["archive"],
        source,
        CI_FACADE["archive_sha256"],
        project="pyshacl-turbo",
    )
    # Official ci_facade consumption has already verified the complete OWL source receipt.
    for key in ("archive", "wheel"):
        if sha(bundle / owl[key]) != CI_OWL[key + "_sha256"]:
            raise ValueError("Original CI OWL peer bytes changed")
    shacl_source, _, shacl_wheel = published_peer("pyshacl-turbo", FACADE, output)
    owl_source, owl_archive, owl_wheel = frozen_owl(output)
    return {
        "SHACL_SOURCE": str(shacl_source),
        "SHACL_WHEEL": str(shacl_wheel),
        "OWLRL_SOURCE": str(owl_source),
        "OWLRL_WHEEL": str(owl_wheel),
        "OWLRL_ARCHIVE": str(owl_archive),
        "OWLRL_SHA256": OWL["archive_sha256"],
    }
