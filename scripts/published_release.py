"""Skip a second full test of a commit whose release is already published (ADR 0031).

A release writes a version commit to main and then tests, tags and publishes it. The
push of that commit starts another run, which has nothing left to release. ``detect``
recognizes that run and ``require`` lets its test jobs be absent. In every doubt
``detect`` says no, and everything is tested.
"""

import json
import os
import re
import subprocess
import sys
from typing import Any

from release_packages import expected_names, registry_json

# The jobs that a run for a published commit skips. All others stay required.
SKIPPED = frozenset(
    {
        "documentation",
        "native-coverage",
        "sdist",
        "tested-wheels",
        "verify",
        "wheel-tests",
        "wheels",
    }
)


def github(path: str) -> Any:
    """One object of GitHub's API. An answer that does not come is an error."""
    command = ["gh", "api", path]
    return json.loads(subprocess.run(command, check=True, capture_output=True, timeout=60).stdout)


def objection(environment: dict[str, str], github=github, registry=registry_json) -> str | None:
    """Why this run has to test everything, or None if its release is published."""
    commit = environment["GITHUB_SHA"]
    version = environment["RELEASE_VERSION"]
    repository = environment["GITHUB_REPOSITORY"]
    if environment["GITHUB_EVENT_NAME"] != "push":
        return "not a push"
    if environment["GITHUB_REF"] != "refs/heads/main":
        return "not the main branch"
    if environment["PREPARED_RELEASE"] != "false":
        return "a release is pending"
    if environment["PREPARED_REVISION"] != commit:
        return "another commit was prepared"
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        return f"no release version: {version!r}"
    tag = f"v{version}"
    tagged = github(f"repos/{repository}/commits/refs/tags/{tag}")
    if tagged["sha"] != commit:
        return f"{tag} is another commit"
    if tagged["commit"]["message"].splitlines()[0] != f"chore(release): prepare {version}":
        return "not a commit that prepares a release"
    release = github(f"repos/{repository}/releases/tags/{tag}")
    if release["tag_name"] != tag or release["draft"] is not False:
        return f"the GitHub release {tag} is not published"
    metadata = registry(f"https://pypi.org/pypi/rdflib-turbo/{version}/json")
    if metadata is None or metadata["info"]["version"] != version:
        return f"PyPI does not have {version}"
    files = sorted(entry["filename"] for entry in metadata["urls"] if entry["yanked"] is False)
    if files != sorted(expected_names(version)):
        return f"PyPI does not have exactly the files of {version}: {files}"
    return None


def detect(environment: dict[str, str], **sources: Any) -> bool:
    """Whether this run tests a commit whose release is already published."""
    try:
        reason = objection(environment, **sources)
    except Exception as error:
        # Every failure means: test everything.
        reason = f"the check failed: {error!r}"
    print(f"Testing everything: {reason}" if reason else "Already published: skipping the tests")
    return reason is None


def failures(needs: dict[str, Any]) -> list[str]:
    """The required jobs that neither passed nor may be absent."""
    if needs.keys() != SKIPPED | {"prepare"}:
        raise ValueError(f"Unexpected required jobs: {sorted(needs)}")
    prepare = needs["prepare"]
    published = (
        prepare["result"] == "success" and prepare.get("outputs", {}).get("published") == "true"
    )
    return [
        name
        for name, job in needs.items()
        if job["result"] != "success"
        and not (published and name in SKIPPED and job["result"] == "skipped")
    ]


def main() -> None:
    command = sys.argv[1]
    if command == "detect":
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write(f"published={str(detect(dict(os.environ))).lower()}\n")
    elif command == "require":
        failed = failures(json.loads(os.environ["RESULTS"]))
        if failed:
            raise SystemExit(f"Required release checks failed: {failed}")
    else:
        raise ValueError(f"Unknown operation: {command}")


if __name__ == "__main__":
    main()
