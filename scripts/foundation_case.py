"""Immutable declarations share verification without sharing accepted inputs."""

from dataclasses import dataclass
from types import MappingProxyType
from typing import Mapping

from foundation_cohort_inputs import normalized_runtime, verify_locked_cohort


@dataclass(frozen=True)
class FoundationCase:
    """One closed pair of original source, producer and dependency identities."""

    base: str
    head: str
    run: int
    versions: Mapping[str, str]
    cohorts: Mapping[str, Mapping[str, str]]

    def __post_init__(self):
        if set(self.versions) != {"base", "head"} or set(self.cohorts) != {"base", "head"}:
            raise ValueError("Exactly two explicitly declared comparison arms are required")
        object.__setattr__(self, "versions", MappingProxyType(dict(self.versions)))
        object.__setattr__(
            self,
            "cohorts",
            MappingProxyType(
                {arm: MappingProxyType(dict(models)) for arm, models in self.cohorts.items()}
            ),
        )

    def verify_run(self, record):
        expected = {
            "id": self.run,
            "head_sha": self.head,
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

    def verify_models(self, locks):
        if set(locks) != set(self.cohorts):
            raise ValueError("Expected exactly the declared base and head model locks")
        shared = set().union(*self.cohorts.values())
        for arm, expected in self.cohorts.items():
            verify_locked_cohort(locks[arm], expected)
            if any(row["name"] in shared - expected.keys() for row in locks[arm]["package"]):
                raise ValueError("Unexpected shared owner outside the declared arm cohort")

    def verify_runtimes(self, locks, receipts):
        if set(locks) != set(self.versions) or set(receipts) != set(self.versions):
            raise ValueError("Expected exactly the declared base and head runtime roles")
        normalized = []
        for arm, version in self.versions.items():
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
