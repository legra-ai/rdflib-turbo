"""Original artifact selection must fail before any substituted input is used."""

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_upgrade_artifacts as artifacts
from foundation_upgrade_inputs import HEAD, RUN, VERSIONS

HOST = {"wheel_tag": "macosx_11_0_arm64", "target": "aarch64-apple-darwin"}


def registry(arm, kind):
    name = artifacts.artifact_name(arm, kind, HOST)
    return {
        "info": {"version": VERSIONS[arm]},
        "urls": [{"filename": name, "packagetype": "sdist" if kind == "source" else "bdist_wheel"}],
    }


@pytest.mark.parametrize("arm", ["base", "head"])
@pytest.mark.parametrize("kind", ["wheel", "source"])
def test_selects_only_the_declared_version_and_host_artifact(arm, kind):
    record = registry(arm, kind)
    assert artifacts.registry_entry(record, arm, kind, HOST) == record["urls"][0]


@pytest.mark.parametrize("defect", ["version", "platform", "duplicate", "kind"])
def test_registry_selection_has_no_latest_or_other_platform_fallback(defect):
    record = registry("base", "wheel")
    if defect == "version":
        record["info"]["version"] = "0.2.1"
    elif defect == "platform":
        record["urls"][0]["filename"] = record["urls"][0]["filename"].replace(
            "macosx_11_0_arm64", "manylinux_2_28_x86_64"
        )
    elif defect == "duplicate":
        record["urls"].append(dict(record["urls"][0]))
    else:
        record["urls"][0]["packagetype"] = "sdist"
    with pytest.raises(ValueError):
        artifacts.registry_entry(record, "base", "wheel", HOST)


def test_pending_producer_is_rejected_before_output_or_download(tmp_path, monkeypatch):
    import json

    calls = []
    record = {
        "id": RUN,
        "head_sha": HEAD,
        "status": "pending",
        "conclusion": None,
        "event": "pull_request",
        "name": "Tests and wheels",
        "repository": {"full_name": "legra-ai/rdflib-turbo"},
        "head_repository": {"full_name": "legra-ai/rdflib-turbo"},
    }

    def run(arguments, *args, **kwargs):
        calls.append(arguments)
        return json.dumps(record)

    monkeypatch.setattr(artifacts, "run", run)
    output = tmp_path / "comparison"
    with pytest.raises(ValueError, match="successful"):
        artifacts.prepare(output, HOST)
    assert not output.exists()
    assert calls == [["gh", "api", f"repos/legra-ai/rdflib-turbo/actions/runs/{RUN}"]]


@pytest.mark.parametrize("same_tree", [True, False])
def test_ci_producer_must_have_the_exact_reviewed_source_tree(tmp_path, monkeypatch, same_tree):
    import json

    producer = "a" * 40
    bundle = tmp_path / "peers"
    bundle.mkdir()
    (bundle / "candidate-inputs.json").write_text(
        json.dumps({"provider_input": {"revision": producer}})
    )
    checkout = tmp_path / "source"
    calls = []

    def run(arguments, *args, **kwargs):
        calls.append(arguments)
        if "fetch" in arguments or "checkout" in arguments:
            return ""
        if arguments[-1] == HEAD + "^{tree}":
            return "c" * 40 + "\n"
        if arguments[-1] == producer + "^{tree}":
            return ("c" if same_tree else "d") * 40 + "\n"
        if arguments[-1] == "HEAD":
            return producer + "\n"
        raise AssertionError(arguments)

    monkeypatch.setattr(artifacts, "run", run)
    if same_tree:
        assert artifacts.bind_producer(checkout, bundle) == producer
        assert any("checkout" in call for call in calls)
    else:
        with pytest.raises(ValueError, match="tree"):
            artifacts.bind_producer(checkout, bundle)
        assert not any("checkout" in call for call in calls)


def test_invalid_producer_identity_fails_before_git(tmp_path, monkeypatch):
    import json

    (tmp_path / "candidate-inputs.json").write_text(
        json.dumps({"provider_input": {"revision": "main"}})
    )
    monkeypatch.setattr(artifacts, "run", lambda *args, **kwargs: pytest.fail("Git must not run"))
    with pytest.raises(ValueError, match="revision"):
        artifacts.bind_producer(tmp_path / "source", tmp_path)
