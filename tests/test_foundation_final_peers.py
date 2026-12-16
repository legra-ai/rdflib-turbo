"""Final CI authorities and unchanged comparison peers have distinct identities."""

import copy
import importlib
import json
import runpy
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))


def records(module):
    return copy.deepcopy(module.CI_FACADE), copy.deepcopy(module.CI_OWL)


def test_exact_current_ci_peers_are_accepted_without_changing_frozen_peers():
    module = importlib.import_module("foundation_final_peers")
    facade, owl = records(module)
    module.verify_ci_records(facade, owl)
    assert module.FACADE["version"] == "0.10.25"
    assert module.OWL["version"] == "0.2.0a13"


@pytest.mark.parametrize("peer", [0, 1])
@pytest.mark.parametrize("field", ["revision", "archive", "archive_sha256"])
def test_ci_peer_substitution_is_rejected(peer, field):
    module = importlib.import_module("foundation_final_peers")
    values = records(module)
    values[peer][field] = "substitution"
    with pytest.raises(ValueError, match="CI peer authority"):
        module.verify_ci_records(*values)


@pytest.mark.parametrize("project", ["pyshacl-turbo", "owlrl-turbo"])
@pytest.mark.parametrize("kind", ["sdist", "bdist_wheel"])
def test_registry_must_supply_the_exact_frozen_original(project, kind):
    module = importlib.import_module("foundation_final_peers")
    identity = module.FACADE if project == "pyshacl-turbo" else module.OWL
    suffix = ".tar.gz" if kind == "sdist" else "-py3-none-any.whl"
    key = "archive_sha256" if kind == "sdist" else "wheel_sha256"
    entry = {
        "filename": project.replace("-", "_") + "-" + identity["version"] + suffix,
        "packagetype": kind,
        "digests": {"sha256": identity[key]},
    }
    record = {"info": {"version": identity["version"]}, "urls": [entry]}
    assert module.registry_entry(record, project, identity, kind) == entry
    entry["digests"]["sha256"] = "0" * 64
    with pytest.raises(ValueError, match="frozen original"):
        module.registry_entry(record, project, identity, kind)


def test_old_guard_still_rejects_current_ci_declaration(tmp_path):
    module = importlib.import_module("foundation_final_peers")
    old = importlib.import_module("foundation_upgrade_facade")
    declaration = {**module.CI_FACADE, "authority": {"revision": module.CI_FACADE["revision"]}}
    (tmp_path / "candidate-inputs.json").write_text(json.dumps({"declaration": declaration}))
    with pytest.raises(ValueError, match="exact verified published facade"):
        old.prepare(tmp_path, tmp_path / "source", tmp_path / "output")


def test_final_entrypoint_selects_only_its_explicit_peer_preparer(tmp_path, monkeypatch):
    controller = importlib.import_module("foundation_upgrade")
    final = importlib.import_module("foundation_final_peers")
    case = importlib.import_module("foundation_final_inputs").CASE
    calls = []
    monkeypatch.setattr(
        controller, "compare", lambda output, **kwargs: calls.append((output, kwargs))
    )
    monkeypatch.setattr(sys, "argv", ["foundation_final.py", "--output", str(tmp_path)])
    runpy.run_path(
        str(Path(__file__).resolve().parents[1] / "scripts/foundation_final.py"),
        run_name="__main__",
    )
    assert calls == [(tmp_path.resolve(), {"case": case, "peer_preparer": final.prepare})]


def test_changed_original_owl_evidence_is_rejected_before_extraction(tmp_path, monkeypatch):
    module = importlib.import_module("foundation_final_peers")
    (tmp_path / "originals").mkdir()

    def download(arguments, *, stdout, check):
        assert check is True
        assert str(module.OWL_EVIDENCE["artifact"]) in arguments[-1]
        stdout.write(b"substituted archive")

    monkeypatch.setattr(module.subprocess, "run", download)
    with pytest.raises(ValueError, match="evidence archive changed"):
        module.frozen_owl(tmp_path)
