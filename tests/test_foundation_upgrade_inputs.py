"""The published-upgrade case must preserve every unrelated input difference."""

import copy
import hashlib
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from foundation_upgrade_inputs import (
    COHORTS,
    HEAD,
    RUN,
    VERSIONS,
    verify_models,
    verify_run,
    verify_runtimes,
)


def runtime_pair(tmp_path):
    locks, receipts = {}, {}
    for arm, version in VERSIONS.items():
        wheel = tmp_path / f"rdflib_turbo-{version}-cp311-abi3-macosx_11_0_arm64.whl"
        wheel.write_bytes(arm.encode())
        digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
        receipts[arm] = {"sdk": str(wheel), "sdk_sha256": digest}
        locks[arm] = {
            "package": [
                {
                    "name": "rdflib-turbo",
                    "version": version,
                    "source": {"path": str(wheel)},
                    "wheels": [{"filename": wheel.name, "hash": "sha256:" + digest}],
                    "dependencies": [{"name": "rdflib"}],
                },
                {"name": "rdflib", "version": "7.6.0"},
                {
                    "name": "measurement",
                    "metadata": {"requires-dist": [{"name": "rdflib-turbo", "path": str(wheel)}]},
                },
            ]
        }
    return locks, receipts


def test_separate_original_provider_versions_are_the_only_permitted_difference(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    before = copy.deepcopy(locks)
    verify_runtimes(locks, receipts)
    assert locks == before


@pytest.mark.parametrize(
    "defect", ["version", "dependency", "registry", "duplicate", "role", "wheel-tag"]
)
def test_runtime_drift_cannot_hide_behind_version_normalization(tmp_path, defect):
    locks, receipts = runtime_pair(tmp_path)
    rows = locks["head"]["package"]
    if defect == "version":
        rows[0]["version"] = "0.2.2"
    elif defect == "dependency":
        rows[0]["dependencies"].append({"name": "unexpected"})
    elif defect == "registry":
        rows[1]["version"] = "7.7.0"
    elif defect == "duplicate":
        rows.append(copy.deepcopy(rows[0]))
    elif defect == "role":
        locks["unexpected"] = locks.pop("base")
    else:
        original = Path(receipts["head"]["sdk"])
        replacement = original.with_name(
            original.name.replace("macosx_11_0_arm64", "manylinux_2_28_x86_64")
        )
        original.rename(replacement)
        receipts["head"]["sdk"] = str(replacement)
        rows[0]["source"]["path"] = str(replacement)
        rows[0]["wheels"][0]["filename"] = replacement.name
        rows[2]["metadata"]["requires-dist"][0]["path"] = str(replacement)
    with pytest.raises(ValueError):
        verify_runtimes(locks, receipts)


def test_mutated_original_wheel_is_rejected(tmp_path):
    locks, receipts = runtime_pair(tmp_path)
    Path(receipts["head"]["sdk"]).write_bytes(b"replacement")
    with pytest.raises(ValueError, match="checksum"):
        verify_runtimes(locks, receipts)


def test_historical_same_version_guard_remains_closed(tmp_path):
    from foundation_cohort_inputs import verify_runtime_pair

    locks, receipts = runtime_pair(tmp_path)
    with pytest.raises(ValueError):
        verify_runtime_pair(locks, receipts, "0.2.0a61")


def test_exact_candidate_run_must_finish_successfully():
    record = {
        "id": RUN,
        "head_sha": HEAD,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }
    verify_run(record)
    for key, value in [
        ("id", RUN + 1),
        ("head_sha", "0" * 40),
        ("status", "in_progress"),
        ("conclusion", "failure"),
        ("event", "workflow_dispatch"),
        ("head_repository", {"full_name": "other/fork"}),
    ]:
        changed = {**record, key: value}
        with pytest.raises(ValueError):
            verify_run(changed)


def test_model_cohort_is_exact_per_arm_and_has_no_extra_shared_owner():
    locks = {
        arm: {
            "package": [
                {
                    "name": name,
                    "version": version,
                    "source": "registry+https://github.com/rust-lang/crates.io-index",
                    "checksum": "a" * 64,
                }
                for name, version in models.items()
            ]
        }
        for arm, models in COHORTS.items()
    }
    verify_models(locks)
    for defect in ("version", "duplicate", "extra"):
        changed = copy.deepcopy(locks)
        if defect == "extra":
            changed["base"]["package"].append(
                next(row for row in changed["head"]["package"] if row["name"] == "xsd-datatypes")
            )
        elif defect == "duplicate":
            changed["head"]["package"].append(copy.deepcopy(changed["head"]["package"][0]))
        else:
            changed["head"]["package"][0]["version"] = "99.0.0"
        with pytest.raises(ValueError):
            verify_models(changed)
