"""Select an actual successful main-branch package run for documentation coverage."""

import json
import os
import urllib.request


def select(runs):
    for run in runs:
        if (
            run["head_branch"] == "main"
            and run["event"] in {"push", "schedule"}
            and run["conclusion"] == "success"
        ):
            return run["id"]
    raise ValueError("No successful main package run supplies measured coverage")


if __name__ == "__main__":
    repository = os.environ["GITHUB_REPOSITORY"]
    request = urllib.request.Request(
        f"https://api.github.com/repos/{repository}/actions/workflows/ci.yml/runs"
        "?branch=main&status=success&per_page=100",
        headers={
            "Authorization": f"Bearer {os.environ['GH_TOKEN']}",
            "Accept": "application/vnd.github+json",
        },
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        selected = select(json.load(response)["workflow_runs"])
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"run-id={selected}\n")
