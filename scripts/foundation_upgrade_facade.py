"""One immutable published facade compatible with both comparison providers."""

import json
import re
from email.parser import Parser
from urllib.request import urlopen
from zipfile import ZipFile

from coverage_archive import freeze
from foundation_cohort_artifacts import download, sha, write_json
from native_coverage import facade_payload

FACADE = {
    "version": "0.10.25",
    "revision": "2c22bdb84c637a653c7e14a60253db3b1a4d7fe1",
    "archive_sha256": "4bf33326f05455fb01dea611ed72a402f16dd68da6ebed91a4773abe3b5bb37d",
    "wheel_sha256": "96d6632e907cb05d09f076606008fa98229af62de7fbcffb1a95474e38ffc996",
}


def registry_entry(record):
    name = f"pyshacl_turbo-{FACADE['version']}-py3-none-any.whl"
    rows = [row for row in record["urls"] if row["filename"] == name]
    if (
        record["info"]["version"] != FACADE["version"]
        or len(rows) != 1
        or rows[0]["packagetype"] != "bdist_wheel"
        or rows[0]["digests"]["sha256"] != FACADE["wheel_sha256"]
    ):
        raise ValueError("Expected the exact original published facade")
    return rows[0]


def verify_wheel(wheel, source, authority):
    expected = {
        name.removeprefix("python/"): value
        for name, value in authority.items()
        if name.startswith("python/pyshacl_turbo/")
    }
    if (
        not expected
        or facade_payload(wheel) != expected
        or any(sha(source / "python" / name) != value for name, value in expected.items())
    ):
        raise ValueError("Published facade payload differs from its original source")
    with ZipFile(wheel) as archive:
        (metadata,) = [name for name in archive.namelist() if name.endswith(".dist-info/METADATA")]
        fields = Parser().parsestr(archive.read(metadata).decode())
    if fields["Name"] != "pyshacl-turbo" or fields["Version"] != FACADE["version"]:
        raise ValueError("Expected the original published facade identity")
    providers = []
    for requirement in fields.get_all("Requires-Dist", []):
        name = re.match(r"[A-Za-z0-9_.-]+", requirement)
        if name and name[0].lower().replace("_", "-") == "rdflib-turbo":
            parts = requirement.split(";", 1)
            marker = parts[1].strip() if len(parts) == 2 else ""
            if marker and re.fullmatch(r"extra\s*==\s*['\"]test['\"]", marker):
                marker = "test"
            providers.append((parts[0].strip(), marker))
    expected_providers = {
        ("rdflib-turbo<0.3,>=0.2.0a71", ""),
        ("rdflib-turbo<0.3,>=0.2.0a71", "test"),
    }
    if len(providers) != 2 or set(providers) != expected_providers:
        raise ValueError("Published facade must admit both original providers without overrides")


def prepare(bundle, source, output):
    declaration = json.loads((bundle / "candidate-inputs.json").read_text())["declaration"]
    if (
        declaration["version"] != FACADE["version"]
        or declaration["authority"]["revision"] != FACADE["revision"]
        or declaration["archive_sha256"] != FACADE["archive_sha256"]
        or declaration["archive"] != "declaration-originals/pyshacl_turbo-0.10.25.tar.gz"
    ):
        raise ValueError("Comparison requires the exact verified published facade declaration")
    freeze(
        bundle / declaration["archive"], source, FACADE["archive_sha256"], project="pyshacl-turbo"
    )
    with urlopen(f"https://pypi.org/pypi/pyshacl-turbo/{FACADE['version']}/json") as response:
        record = json.load(response)
    write_json(output / "authority/comparison-facade-registry.json", record)
    entry = registry_entry(record)
    wheel = output / "originals/comparison-facade" / entry["filename"]
    download(entry, wheel)
    verify_wheel(wheel, source, declaration["authority"]["files"])
    write_json(output / "authority/comparison-facade.json", {**FACADE, "wheel": str(wheel)})
    return {"SHACL_SOURCE": str(source), "SHACL_WHEEL": str(wheel)}
