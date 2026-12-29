"""Only a run for a commit that is already published may skip its tests (ADR 0031)."""

import copy
import json
import subprocess
import sys
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
try:
    import published_release
finally:
    sys.path.pop(0)

COMMIT = "9850eebe5e74995c39fc50d408c870c6eefac5dc"
VERSION = "0.2.54"
ENVIRONMENT = {
    "GITHUB_EVENT_NAME": "push",
    "GITHUB_REF": "refs/heads/main",
    "GITHUB_REPOSITORY": "legra-ai/rdflib-turbo",
    "GITHUB_SHA": COMMIT,
    "PREPARED_RELEASE": "false",
    "PREPARED_REVISION": COMMIT,
    "RELEASE_VERSION": VERSION,
}
TAG = f"repos/legra-ai/rdflib-turbo/commits/refs/tags/v{VERSION}"
RELEASE = f"repos/legra-ai/rdflib-turbo/releases/tags/v{VERSION}"
PYPI = f"https://pypi.org/pypi/rdflib-turbo/{VERSION}/json"
ANSWERS = {
    TAG: {
        "sha": COMMIT,
        "commit": {"message": f"chore(release): prepare {VERSION}\n\nRelease source: 2aa3487b"},
    },
    RELEASE: {"tag_name": f"v{VERSION}", "draft": False},
    PYPI: {
        "info": {"version": VERSION},
        "urls": [
            {"filename": f"rdflib_turbo-{VERSION}{end}", "yanked": False}
            for end in (
                ".tar.gz",
                "-cp311-abi3-macosx_11_0_arm64.whl",
                "-cp311-abi3-manylinux_2_28_aarch64.whl",
                "-cp311-abi3-manylinux_2_28_x86_64.whl",
                "-cp311-abi3-win_amd64.whl",
            )
        ],
    },
}


def detected(environment=(), answers=ANSWERS):
    sources = {"github": answers.__getitem__, "registry": answers.__getitem__}
    return published_release.detect({**ENVIRONMENT, **dict(environment)}, **sources)


def test_a_published_version_commit_needs_no_second_test():
    assert detected()


@pytest.mark.parametrize(
    ("name", "value"),
    [
        ("GITHUB_EVENT_NAME", "pull_request"),
        ("GITHUB_EVENT_NAME", "schedule"),
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF", "refs/heads/other"),
        ("GITHUB_SHA", "2" * 40),
        # A release that stopped halfway has to go on, with all its tests.
        ("PREPARED_RELEASE", "true"),
        ("PREPARED_RELEASE", ""),
        ("PREPARED_REVISION", "2" * 40),
        ("RELEASE_VERSION", ""),
        ("RELEASE_VERSION", "0.2.55"),
    ],
)
def test_every_other_run_tests_everything(name, value):
    assert not detected({name: value})


def changed(address, change):
    answers = copy.deepcopy(ANSWERS)
    change(answers[address])
    return answers


@pytest.mark.parametrize(
    ("address", "change"),
    [
        (TAG, lambda tag: tag.update(sha="2" * 40)),
        (TAG, lambda tag: tag["commit"].update(message="fix(graph): something else")),
        (TAG, lambda tag: tag["commit"].update(message="chore(release): prepare 0.2.53")),
        (TAG, lambda tag: tag["commit"].update(message="")),
        (RELEASE, lambda release: release.update(draft=True)),
        (RELEASE, lambda release: release.update(draft=None)),
        (RELEASE, lambda release: release.update(tag_name="v0.2.53")),
        (PYPI, lambda project: project["urls"].pop()),
        (PYPI, lambda project: project["urls"].append(project["urls"][0])),
        (PYPI, lambda project: project["urls"][0].update(filename="other.whl")),
        (PYPI, lambda project: project["urls"][0].update(yanked=True)),
        (PYPI, lambda project: project["info"].update(version="0.2.53")),
        *[(address, dict.clear) for address in ANSWERS],
    ],
)
def test_every_unexpected_answer_means_testing_everything(address, change):
    assert not detected(answers=changed(address, change))


@pytest.mark.parametrize("address", ANSWERS)
@pytest.mark.parametrize(
    "error", [TimeoutError(), OSError("no network"), subprocess.CalledProcessError(1, "gh")]
)
def test_every_failed_question_means_testing_everything(address, error):
    def ask(asked):
        if asked == address:
            raise error
        return ANSWERS[asked]

    assert not published_release.detect(ENVIRONMENT, github=ask, registry=ask)


def test_pypi_without_the_version_means_testing_everything():
    assert not detected(answers={**ANSWERS, PYPI: None})


def needs(published, **results):
    found = {name: {"result": "success", "outputs": {}} for name in published_release.SKIPPED}
    found["prepare"] = {"result": "success", "outputs": {"published": published}}
    for name, result in results.items():
        found[name.replace("_", "-")]["result"] = result
    return found


ALL_SKIPPED = {name.replace("-", "_"): "skipped" for name in published_release.SKIPPED}


@pytest.mark.parametrize("published", ["true", "false", "", None])
def test_checks_that_pass_are_enough(published):
    assert published_release.failures(needs(published)) == []


def test_a_published_commit_may_skip_all_its_tests():
    assert published_release.failures(needs("true", **ALL_SKIPPED)) == []


@pytest.mark.parametrize("published", ["false", "", None, True, "True"])
@pytest.mark.parametrize("name", sorted(published_release.SKIPPED))
def test_no_other_run_may_skip_a_test(published, name):
    assert published_release.failures(needs(published, **{name: "skipped"})) == [name]


@pytest.mark.parametrize("published", ["true", "false"])
@pytest.mark.parametrize("result", ["failure", "cancelled", "", "unknown"])
@pytest.mark.parametrize("name", sorted(published_release.SKIPPED))
def test_a_job_that_did_not_pass_fails_every_run(published, result, name):
    assert published_release.failures(needs(published, **{name: result})) == [name]


@pytest.mark.parametrize("result", ["failure", "cancelled", "skipped"])
def test_nothing_may_be_skipped_when_the_preparation_did_not_pass(result):
    found = needs("true", prepare=result, **ALL_SKIPPED)
    assert set(published_release.failures(found)) == set(found)


def test_the_required_jobs_are_known():
    for change in (lambda jobs: jobs.pop("verify"), lambda jobs: jobs.update(more={})):
        jobs = needs("true")
        change(jobs)
        with pytest.raises(ValueError, match="required jobs"):
            published_release.failures(jobs)


@pytest.mark.parametrize(("skipped", "status"), [(True, 0), (False, 1)])
def test_the_command_that_the_workflow_runs(skipped, status):
    results = needs("true" if skipped else "false", **ALL_SKIPPED)
    found = subprocess.run(
        [sys.executable, ROOT / "scripts/published_release.py", "require"],
        env={"RESULTS": json.dumps(results)},
        capture_output=True,
        text=True,
    )
    assert found.returncode == status, found.stderr


def test_the_workflow_uses_this_and_nothing_else():
    jobs = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())["jobs"]
    condition = "needs.prepare.outputs.published != 'true'"
    assert {name for name, job in jobs.items() if condition in job.get("if", "")} == (
        published_release.SKIPPED
    )
    assert set(jobs["test"]["needs"]) == published_release.SKIPPED | {"prepare"}
    assert jobs["test"]["if"].startswith("always() && ")
    assert jobs["publish"]["needs"] == ["prepare", "test"]
    assert "outputs.release == 'true'" in jobs["publish"]["if"]
    # Any problem in the check leaves the output empty, and then all jobs run.
    [step] = [step for step in jobs["prepare"]["steps"] if step.get("id") == "published"]
    assert step["continue-on-error"] is True
    assert "github.event_name == 'push'" in step["if"]
    # The rules are those of this run, also when it finishes an older release.
    [checkout, require] = jobs["test"]["steps"][1:3]
    assert "with" not in checkout
    assert require["run"].endswith("scripts/published_release.py require")
