"""Only the declared provider test-extra ranges may differ, with exact peers."""

import copy
import hashlib
import sys
from email.message import Message
from email.parser import Parser
from pathlib import Path
from zipfile import ZipFile, ZipInfo

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

from foundation_current_inputs import CASE
from foundation_upgrade_inputs import verify_runtimes as historical_runtime

RANGES = {
    "base": {"owlrl-turbo": ">=0.2.0a1,<0.3", "pyshacl-turbo": ">=0.5.0"},
    "head": {"owlrl-turbo": ">=0.2.0a13,<0.3", "pyshacl-turbo": ">=0.10.25,<0.11"},
}
PEERS = {"owlrl-turbo": "0.2.0a13", "pyshacl-turbo": "0.10.25"}


def runtime_pair(tmp_path, *, case=CASE, ranges=RANGES):
    locks, receipts = {}, {}
    for arm, version in case.versions.items():
        wheel = tmp_path / f"rdflib_turbo-{version}-cp311-abi3-manylinux_2_28_x86_64.whl"
        fields = Message()
        fields["Name"], fields["Version"] = "rdflib-turbo", version
        for name, specifier in ranges[arm].items():
            fields["Requires-Dist"] = f"{name}{specifier} ; extra == 'test'"
        with ZipFile(wheel, "w") as bundle:
            # Two arms of one version write the same file twice, so its bytes, and
            # with them the checksum, may not depend on the time.
            member = ZipInfo(
                f"rdflib_turbo-{version}.dist-info/METADATA", date_time=(1980, 1, 1, 0, 0, 0)
            )
            bundle.writestr(member, str(fields))
        digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
        receipts[arm] = {"sdk": str(wheel), "sdk_sha256": digest}
        locks[arm] = {
            "package": [
                {
                    "name": "rdflib-turbo",
                    "version": version,
                    "source": {"path": str(wheel)},
                    "wheels": [{"filename": wheel.name, "hash": "sha256:" + digest}],
                    "metadata": {
                        "requires-dist": [
                            {"name": name, "marker": "extra == 'test'", "specifier": specifier}
                            for name, specifier in ranges[arm].items()
                        ]
                        + [{"name": "rdflib", "specifier": ">=7.3,<8"}]
                    },
                },
                *({"name": name, "version": value} for name, value in PEERS.items()),
                {"name": "rdflib", "version": "7.6.0"},
                {
                    "name": "shacl-comparison-runtime",
                    "source": {"virtual": "."},
                    "metadata": {"requires-dist": [{"name": "rdflib-turbo", "path": str(wheel)}]},
                },
            ]
        }
    return locks, receipts


def test_equal_versions_give_equal_wheels_whenever_they_are_written(tmp_path, monkeypatch):
    receipts = []
    for moment in (1_700_000_000, 1_700_000_010):
        monkeypatch.setattr("time.time", lambda moment=moment: moment)
        receipts.append(runtime_pair(tmp_path)[1])
    assert receipts[0] == receipts[1]


def test_current_original_test_ranges_accept_only_the_same_compatible_peer_runtime(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    before = copy.deepcopy(locks)
    CASE.verify_runtimes(locks, receipts)
    assert locks == before


@pytest.mark.parametrize(
    "defect",
    [
        "peer-version",
        "missing-peer",
        "duplicate-peer",
        "range",
        "marker",
        "missing-range",
        "duplicate-range",
        "extra-metadata",
        "registry",
        "ordinary-requirement",
    ],
)
def test_declared_ranges_cannot_hide_runtime_or_requirement_drift(tmp_path, defect):
    locks, receipts = runtime_pair(tmp_path)
    rows = locks["head"]["package"]
    requirements = rows[0]["metadata"]["requires-dist"]
    if defect == "peer-version":
        for lock in locks.values():
            lock["package"][1]["version"] = "0.2.0a12"
    elif defect == "missing-peer":
        rows.pop(1)
    elif defect == "duplicate-peer":
        rows.append(copy.deepcopy(rows[1]))
    elif defect == "range":
        requirements[0]["specifier"] = ">=0.2.0a14,<0.3"
    elif defect == "marker":
        requirements[0]["marker"] = "extra == 'other'"
    elif defect == "missing-range":
        requirements.pop(0)
    elif defect == "duplicate-range":
        requirements.append(copy.deepcopy(requirements[0]))
    elif defect == "extra-metadata":
        requirements[0]["extras"] = ["unexpected"]
    elif defect == "registry":
        rows[3]["version"] = "7.7.0"
    else:
        requirements[2]["specifier"] = ">=7.7,<8"
    with pytest.raises(ValueError):
        CASE.verify_runtimes(locks, receipts)


def test_historical_runtime_guard_does_not_accept_current_range_changes(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    with pytest.raises(ValueError):
        historical_runtime(locks, receipts)


@pytest.mark.parametrize(
    "defect", ["range", "marker", "version", "duplicate-record", "duplicate-peer"]
)
def test_original_wheel_metadata_cannot_be_replaced_by_a_matching_lock(tmp_path, defect):
    locks, receipts = runtime_pair(tmp_path)
    wheel = Path(receipts["head"]["sdk"])
    with ZipFile(wheel) as bundle:
        (name,) = bundle.namelist()
        fields = Parser().parsestr(bundle.read(name).decode())
    if defect == "version":
        fields.replace_header("Version", "0.2.2")
    elif defect == "duplicate-peer":
        fields["Requires-Dist"] = fields.get_all("Requires-Dist")[0]
    content = str(fields)
    if defect == "range":
        content = content.replace(">=0.2.0a13,<0.3", ">=0.2.0a14,<0.3")
    elif defect == "marker":
        content = content.replace("extra == 'test'", "extra == 'other'")
    with ZipFile(wheel, "w") as bundle:
        bundle.writestr(name, content)
        if defect == "duplicate-record":
            bundle.writestr("unexpected.dist-info/METADATA", content)
    # Even independently hashed bytes cannot substitute a different declaration.
    digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
    receipts["head"]["sdk_sha256"] = digest
    locks["head"]["package"][0]["wheels"][0]["hash"] = "sha256:" + digest
    with pytest.raises(ValueError):
        CASE.verify_runtimes(locks, receipts)


def test_current_case_retains_original_wheel_checksum_verification(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    with ZipFile(receipts["head"]["sdk"], "a") as bundle:
        bundle.writestr("unexpected.txt", "changed original")
    with pytest.raises(ValueError, match="checksum"):
        CASE.verify_runtimes(locks, receipts)


def test_nt_runtime_keeps_both_optional_companion_packages_absent(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    for lock in locks.values():
        lock["package"] = [row for row in lock["package"] if row["name"] not in PEERS]
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        owner["name"] = "foundation-nt-runtime"
    CASE.verify_runtimes(locks, receipts)


def test_shacl_runtime_cannot_omit_both_declared_companions(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    for lock in locks.values():
        lock["package"] = [row for row in lock["package"] if row["name"] not in PEERS]
    with pytest.raises(ValueError):
        CASE.verify_runtimes(locks, receipts)


@pytest.mark.parametrize("defect", ["unknown-owner", "nt-peer-leak", "nt-test-extra"])
def test_runtime_profiles_cannot_hide_optional_peer_activation(tmp_path, defect):
    locks, receipts = runtime_pair(tmp_path)
    for lock in locks.values():
        owner = next(row for row in lock["package"] if row.get("source") == {"virtual": "."})
        owner["name"] = (
            "unexpected-runtime" if defect == "unknown-owner" else "foundation-nt-runtime"
        )
        if defect == "nt-test-extra":
            lock["package"] = [row for row in lock["package"] if row["name"] not in PEERS]
            owner["metadata"]["requires-dist"][0]["extras"] = ["test"]
    with pytest.raises(ValueError):
        CASE.verify_runtimes(locks, receipts)
