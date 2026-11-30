"""The independent docs publisher deploys an artifact a finished job uploaded."""

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]


def jobs():
    return yaml.safe_load((ROOT / ".github/workflows/documentation.yml").read_text())["jobs"]


def actions(job):
    return [step["uses"].split("@", 1)[0] for step in job.get("steps", []) if "uses" in step]


def test_pages_deploy_job_only_deploys_an_artifact_a_finished_job_uploaded():
    workflow = jobs()
    deploying = [name for name, job in workflow.items() if "actions/deploy-pages" in actions(job)]
    uploading = [
        name for name, job in workflow.items() if "actions/upload-pages-artifact" in actions(job)
    ]
    assert deploying == ["deploy"]
    assert uploading == ["site"]
    deploy = workflow["deploy"]
    # Re-running the failed deploy job must not add a second "github-pages" artifact,
    # and the artifact listing must not race the upload in the same job.
    assert actions(deploy) == ["actions/deploy-pages"]
    assert deploy["needs"] == "site"
    assert deploy["environment"]["name"] == "github-pages"
    assert deploy["permissions"] == {"pages": "write", "id-token": "write"}
    assert workflow["site"]["if"] == (
        "github.ref == 'refs/heads/main' && github.event_name != 'pull_request'"
    )
    assert workflow["site"]["needs"] == "build"
    defaults = yaml.safe_load((ROOT / ".github/workflows/documentation.yml").read_text())
    assert "pages" not in workflow["site"].get("permissions", defaults["permissions"])


def test_documentation_workflow_is_the_only_pages_publisher():
    publishers = []
    for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
        for name, job in yaml.safe_load(path.read_text())["jobs"].items():
            if "actions/deploy-pages" in actions(job):
                publishers.append((path.name, name))
    assert publishers == [("documentation.yml", "deploy")]
