"""Authenticate supplementary SHACL inputs without changing inference replay policy.

The caller names an immutable successful public workflow revision and artifact.
Keep the original ZIP and GitHub digest beside the extracted inputs so subsequent
SHACL measurements cannot be confused with the original inference-only run.
"""

import json
import re
import subprocess

from comparison_replay_inputs import digest, extract_safe


def download_original(run_id, revision, name, output, *, event):
    if event not in {"push", "workflow_dispatch"}:
        raise ValueError("Expected an explicit push or workflow dispatch origin")
    if run_id <= 0 or re.fullmatch(r"[0-9a-f]{40}", revision) is None or not name:
        raise ValueError("Expected an exact positive run, full source SHA and artifact name")
    prefix = "repos/legra-ai/rdflib-turbo/actions"
    origin = json.loads(subprocess.check_output(["gh", "api", f"{prefix}/runs/{run_id}"]))
    expected = {
        "id": run_id,
        "event": event,
        "conclusion": "success",
        "head_sha": revision,
        "path": ".github/workflows/ci.yml",
    }
    if (
        any(origin.get(key) != value for key, value in expected.items())
        or origin.get("head_repository", {}).get("full_name") != "legra-ai/rdflib-turbo"
    ):
        raise ValueError("Supplementary inputs require the exact successful public workflow")
    inventory = json.loads(
        subprocess.check_output(["gh", "api", f"{prefix}/runs/{run_id}/artifacts"])
    )
    matches = [artifact for artifact in inventory["artifacts"] if artifact["name"] == name]
    if len(matches) != 1:
        raise ValueError("Expected exactly one named original artifact")
    artifact = matches[0]
    if (
        artifact["expired"]
        or re.fullmatch(r"sha256:[0-9a-f]{64}", artifact.get("digest", "")) is None
    ):
        raise ValueError("Original artifact is expired or lacks its immutable ZIP digest")
    output.mkdir(exist_ok=False)
    for filename, value in [("run.json", origin), ("artifact.json", artifact)]:
        (output / filename).write_text(json.dumps(value, indent=2) + "\n")
    archive = output / "original.zip"
    with archive.open("wb") as stream:
        subprocess.run(
            ["gh", "api", "--allow-escape-sequences", f"{prefix}/artifacts/{artifact['id']}/zip"],
            stdout=stream,
            check=True,
        )
    if digest(archive) != artifact["digest"].removeprefix("sha256:"):
        raise ValueError("Downloaded original artifact ZIP digest differs from GitHub")
    inputs = output / "inputs"
    extract_safe(archive, inputs)
    return inputs


def prepare(output):
    """Freeze the two original authorities; this command performs no timings."""
    output.mkdir(exist_ok=False)
    sources = [
        (
            "sdk",
            46310648923,
            "4260a9361a4a32f0b74f48fb6460754e00b3d506",
            "performance-comparison-inputs",
            "workflow_dispatch",
        ),
        (
            "facade",
            46290273253,
            "104aca6135c5601790f364030645d69b31a53258",
            "candidate-facade-evidence",
            "push",
        ),
    ]
    request = {"kind": "supplementary-shacl-original-inputs", "sources": sources}
    (output / "request.json").write_text(json.dumps(request, indent=2) + "\n")
    for role, run, revision, artifact, event in sources:
        download_original(run, revision, artifact, output / role, event=event)


if __name__ == "__main__":
    import argparse
    from pathlib import Path

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    prepare(parser.parse_args().output.resolve())
