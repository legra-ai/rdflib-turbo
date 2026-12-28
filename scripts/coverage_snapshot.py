"""Select an actual successful main-branch package run for documentation coverage."""

import json
import os
import urllib.request


def select(runs, measured):
    """The latest successful run on main that measured coverage.

    A run for a commit that was already published skips its tests, and has none.
    """
    for run in runs:
        if (
            run["head_branch"] == "main"
            and run["event"] in {"push", "schedule"}
            and run["conclusion"] == "success"
            and measured(run["id"])
        ):
            return run["id"]
    raise ValueError("No successful main package run supplies measured coverage")


def actions(path):
    """One answer about the workflow runs of this repository."""
    request = urllib.request.Request(
        f"https://api.github.com/repos/{os.environ['GITHUB_REPOSITORY']}/actions/{path}",
        headers={
            "Authorization": f"Bearer {os.environ['GH_TOKEN']}",
            "Accept": "application/vnd.github+json",
        },
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def has_coverage(identifier):
    """Whether a run still has the coverage that it measured."""
    found = actions(f"runs/{identifier}/artifacts?name=native-rust-coverage")["artifacts"]
    return any(not artifact["expired"] for artifact in found)


if __name__ == "__main__":
    runs = actions("workflows/ci.yml/runs?branch=main&status=success&per_page=100")
    selected = select(runs["workflow_runs"], has_coverage)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"run-id={selected}\n")
