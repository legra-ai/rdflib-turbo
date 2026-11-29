"""The coverage site deploys from a job that never uploads its own Pages artifact."""

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]


def jobs():
    return yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())["jobs"]


def actions(job):
    return [step["uses"].split("@", 1)[0] for step in job.get("steps", []) if "uses" in step]


def test_pages_deploy_job_only_deploys_an_artifact_a_finished_job_uploaded():
    workflow = jobs()
    deploying = [name for name, job in workflow.items() if "actions/deploy-pages" in actions(job)]
    uploading = [
        name for name, job in workflow.items() if "actions/upload-pages-artifact" in actions(job)
    ]
    assert deploying == ["publish-coverage"]
    assert uploading == ["coverage-site"]
    deploy = workflow["publish-coverage"]
    # Re-running the failed deploy job must not add a second "github-pages" artifact,
    # and the artifact listing must not race the upload in the same job.
    assert actions(deploy) == ["actions/deploy-pages"]
    assert deploy["needs"] == "coverage-site"
    assert deploy["environment"]["name"] == "github-pages"
    assert deploy["permissions"] == {"pages": "write", "id-token": "write"}
    assert workflow["coverage-site"]["if"] == "github.ref == 'refs/heads/main'"
    assert "pages" not in workflow["coverage-site"]["permissions"]
