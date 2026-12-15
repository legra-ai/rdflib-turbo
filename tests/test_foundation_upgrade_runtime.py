"""Both measured arms must use identical peers and unrelated runtime inputs."""

import copy
import hashlib
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import foundation_upgrade_runtime as runtime
from foundation_upgrade_inputs import VERSIONS


@pytest.mark.parametrize("drift", [False, True])
def test_paired_runtime_creation_preserves_peers_and_rejects_drift(tmp_path, monkeypatch, drift):
    peer = tmp_path / "peer"
    (peer / "benchmarks").mkdir(parents=True)
    (peer / "tests/fixtures").mkdir(parents=True)
    for name in [
        "uv.lock",
        "benchmarks/matrix.py",
        "tests/fixtures/pipeline-shapes.ttl",
        "benchmarks/companions.py",
        "benchmarks/inference_fanout.py",
    ]:
        (peer / name).write_text(name)
    facade, owl = tmp_path / "facade.whl", tmp_path / "owl.whl"
    facade.write_bytes(b"same facade")
    owl.write_bytes(b"same owl")
    wheels = {}
    for arm, version in VERSIONS.items():
        wheel = tmp_path / f"rdflib_turbo-{version}-cp311-abi3-macosx_11_0_arm64.whl"
        wheel.write_bytes(arm.encode())
        wheels[arm] = str(wheel)
    inputs = {
        "peers": {"SHACL_SOURCE": str(peer), "SHACL_WHEEL": str(facade), "OWLRL_WHEEL": str(owl)},
        "wheels": wheels,
        "sources": {arm: {"expected_identity": {"arm": arm}} for arm in VERSIONS},
    }
    before = copy.deepcopy(inputs)
    output = tmp_path / "comparison"
    (output / "work").mkdir(parents=True)
    calls = []

    def pin(project):
        project.mkdir()
        (project / ".python-version").write_text("3.13.18\n")

    def builder(project, receipt, frozen, logs):
        arm = project.name.rsplit("-", 1)[1]
        assert frozen == peer / "uv.lock"
        assert receipt["facade"] == str(facade) and receipt["owl"] == str(owl)
        assert receipt["sdk"] == wheels[arm]
        assert receipt["sdk_sha256"] == hashlib.sha256(Path(wheels[arm]).read_bytes()).hexdigest()
        calls.append(project.name)
        reference = "7.7.0" if drift and project.name == "nt-head" else "7.6.0"
        (project / "pyproject.toml").write_text('[project]\nname="measurement"\nversion="0.0.0"\n')
        (project / "uv.lock").write_text(
            f'[[package]]\nname="rdflib-turbo"\nversion="{VERSIONS[arm]}"\n'
            f"source={{path={json.dumps(wheels[arm])}}}\n"
            f'wheels=[{{filename={json.dumps(Path(wheels[arm]).name)},hash="sha256:{receipt["sdk_sha256"]}"}}]\n'
            f'[[package]]\nname="rdflib"\nversion="{reference}"\n'
            f'[[package]]\nname="measurement"\nmetadata={{requires-dist=[{{name="rdflib-turbo",path={json.dumps(wheels[arm])}}}]}}\n'
        )

    monkeypatch.setattr(runtime, "pin", pin)
    monkeypatch.setattr(runtime, "original_runtime", builder)
    monkeypatch.setattr(runtime, "nt_runtime", builder)
    if drift:
        with pytest.raises(ValueError, match="Unrelated"):
            runtime.prepare(inputs, output)
        assert not (output / "authority/paired-runtime-inputs.json").exists()
    else:
        projects = runtime.prepare(inputs, output)
        assert set(projects) == {"shacl", "nt"}
        for suite, arms in projects.items():
            assert set(arms) == {"base", "head"}
            for arm, entry in arms.items():
                record = json.loads(Path(entry["receipt"]).read_text())
                assert record["expected_identity"] == {"arm": arm}
                assert set(entry["inputs"]) == {"pyproject.toml", "uv.lock", ".python-version"}
        assert (output / "authority/paired-runtime-inputs.json").is_file()
    assert calls == ["shacl-base", "shacl-head", "nt-base", "nt-head"]
    assert inputs == before
