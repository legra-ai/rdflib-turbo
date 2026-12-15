"""Input boundary for the separately declared December 15 foundation upgrade.

This validates input consistency, not artifact provenance or performance. The
historical December 9 experiment retains its original, closed input guards.
"""

import argparse
import json
from pathlib import Path

from foundation_cohort_inputs import normalized_runtime, verify_locked_cohort

BASE = "fe49fb44f0fc9c5daed220deb86153a545b50c02"
HEAD = "2ac5d1d1950f7da17435ae8ab0d12c3b1318374b"
RUN = 49470412945
VERSIONS = {"base": "0.2.0a71", "head": "0.2.1"}
COHORTS = {
    "base": {
        "datalog-structural-model": "3.2.15",
        "rdf-reasoning": "2.18.0",
        "rdf-structural-model": "0.7.11",
        "shacl-structural-model": "6.5.11",
        "iri-rfc3987": "0.3.15",
        "inference-engine": "0.1.0-alpha.33",
        "store-facade-model": "0.2.21",
    },
    "head": {
        "datalog-structural-model": "3.2.41",
        "rdf-reasoning": "2.23.2",
        "rdf-structural-model": "0.7.30",
        "shacl-structural-model": "6.5.21",
        "iri-rfc3987": "0.3.21",
        "inference-engine": "0.1.0-alpha.39",
        "store-facade-model": "0.2.34",
        "xsd-datatypes": "0.1.0-alpha.3",
    },
}


def verify_run(record):
    expected = {
        "id": RUN,
        "head_sha": HEAD,
        "status": "completed",
        "conclusion": "success",
        "event": "pull_request",
        "name": "Tests and wheels",
    }
    if not isinstance(record, dict) or any(
        record.get(key) != value for key, value in expected.items()
    ):
        raise ValueError("Expected the exact successful published-upgrade candidate run")
    for key in ("repository", "head_repository"):
        repository = record.get(key)
        if (
            not isinstance(repository, dict)
            or repository.get("full_name") != "legra-ai/rdflib-turbo"
        ):
            raise ValueError("Candidate inputs must belong to the declared public repository")


def verify_models(locks):
    if set(locks) != set(COHORTS):
        raise ValueError("Expected exactly the declared base and head model locks")
    shared = set().union(*COHORTS.values())
    for arm, expected in COHORTS.items():
        verify_locked_cohort(locks[arm], expected)
        if any(row["name"] in shared - expected.keys() for row in locks[arm]["package"]):
            raise ValueError("Unexpected shared owner outside the declared arm cohort")


def verify_runtimes(locks, receipts):
    if set(locks) != set(VERSIONS) or set(receipts) != set(VERSIONS):
        raise ValueError("Expected exactly the declared base and head runtime roles")
    normalized = []
    for arm, version in VERSIONS.items():
        lock = normalized_runtime(locks[arm], receipts[arm], version)
        provider = next(row for row in lock["package"] if row["name"] == "rdflib-turbo")
        # Only the independently checked provider version joins its artifact
        # path/hash in normalization. All dependencies and settings stay exact.
        provider["version"] = "@verified-original-provider-version"
        wheel = provider["wheels"][0]
        prefix = f"rdflib_turbo-{version}-"
        if not wheel["filename"].startswith(prefix):
            raise ValueError("Original provider wheel name differs from its declared version")
        wheel["filename"] = wheel["filename"].replace(
            prefix, "rdflib_turbo-@verified-original-provider-version-", 1
        )
        normalized.append(lock)
    if normalized[0] != normalized[1]:
        raise ValueError("Unrelated runtime dependencies or settings differ")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("run-record", "model-locks", "runtime-locks", "receipts"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    verify_run(json.loads(args.run_record.read_text()))
    verify_models(json.loads(args.model_locks.read_text()))
    verify_runtimes(
        json.loads(args.runtime_locks.read_text()), json.loads(args.receipts.read_text())
    )
    print(
        json.dumps(
            {
                "base": BASE,
                "head": HEAD,
                "input_consistency": "accepted",
                "performance": "NOT_MEASURED",
            }
        )
    )


if __name__ == "__main__":
    main()
