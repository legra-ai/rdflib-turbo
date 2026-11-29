"""Dependency-update pairs must retain every unrelated build input exactly."""

import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from comparison_dependencies import verify_paired_inputs  # noqa: E402

SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
VERSIONS = {
    "inference-engine": ("0.1.0-alpha.7", "0.1.0-alpha.10"),
    "rdf-structural-model": ("0.7.0", "0.7.1"),
    "shacl-structural-model": ("6.5.1", "6.5.3"),
}


def write(root, name, text):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def fixture(root, arm):
    root.mkdir()
    write(root, "Cargo.toml", '[workspace]\nmembers=[".","crates/engine","crates/python"]\n')
    for name in ["uv.lock", "pyproject.toml", "rust-toolchain.toml", ".cargo/config.toml"]:
        write(root, name, "unchanged\n")
    manifest = '[package]\nname="engine"\n[dependencies]\n'
    lock = "version=4\n"
    for name, versions in VERSIONS.items():
        version = versions[arm]
        checksum = ("a" if arm == 0 else "b") * 64
        manifest += f'{name}={{version="={version}",optional=true}}\n'
        lock += f'[[package]]\nname="{name}"\nversion="{version}"\nsource="{SOURCE}"\nchecksum="{checksum}"\n'
    manifest += 'serde="1"\n[features]\ndefault=[]\n'
    write(root, "crates/engine/Cargo.toml", manifest)
    write(root, "crates/python/Cargo.toml", '[package]\nname="bindings"\n')
    lock += (
        f'[[package]]\nname="serde"\nversion="1.0.0"\nsource="{SOURCE}"\nchecksum="{"c" * 64}"\n'
    )
    write(root, "Cargo.lock", lock)


class DependencyPairTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base, self.head = [Path(self.temp.name) / name for name in ["base", "head"]]
        fixture(self.base, 0)
        fixture(self.head, 1)

    def change(self, file, old, new):
        path = self.head / file
        source = path.read_text()
        self.assertIn(old, source)
        path.write_text(source.replace(old, new))

    def test_explicit_model_update_records_all_exact_versions_and_checksums(self):
        delta = verify_paired_inputs(self.base, self.head, "model-update")["changes"]
        self.assertEqual({row["name"] for row in delta}, set(VERSIONS))
        for row in delta:
            self.assertEqual(row["base"]["version"], VERSIONS[row["name"]][0])
            self.assertEqual(row["head"]["version"], VERSIONS[row["name"]][1])
            self.assertEqual(row["head"]["checksum"], "b" * 64)

    def test_identical_policy_keeps_rejecting_changed_locks(self):
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            verify_paired_inputs(self.base, self.head, "identical")
        self.assertEqual(verify_paired_inputs(self.base, self.base, "identical")["changes"], [])

    def test_unrelated_dependency_and_added_package_are_rejected(self):
        self.change("Cargo.lock", 'version="1.0.0"', 'version="1.0.1"')
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "model-update")

    def test_unrelated_manifest_features_and_configuration_are_rejected(self):
        for file, old, new in [
            ("crates/engine/Cargo.toml", 'serde="1"', 'serde="2"'),
            ("crates/engine/Cargo.toml", "default=[]", 'default=["extra"]'),
            ("crates/python/Cargo.toml", 'name="bindings"', 'name="other"'),
            (".cargo/config.toml", "unchanged", "changed"),
        ]:
            with self.subTest(file=file, new=new):
                original = (self.head / file).read_text()
                self.change(file, old, new)
                with self.assertRaises(ValueError):
                    verify_paired_inputs(self.base, self.head, "model-update")
                (self.head / file).write_text(original)

    def test_unpinned_or_mismatched_manifest_versions_are_rejected(self):
        for pin in [">=6.5.3", "=6.5.2"]:
            with self.subTest(pin=pin):
                original = (self.head / "crates/engine/Cargo.toml").read_text()
                self.change("crates/engine/Cargo.toml", "=6.5.3", pin)
                with self.assertRaises(ValueError):
                    verify_paired_inputs(self.base, self.head, "model-update")
                (self.head / "crates/engine/Cargo.toml").write_text(original)

    def test_common_nonregistry_model_declarations_are_rejected(self):
        for field in ['path="../other"', 'git="https://example.org/other"']:
            with self.subTest(field=field):
                originals = {}
                for root in [self.base, self.head]:
                    path = root / "crates/engine/Cargo.toml"
                    originals[path] = path.read_text()
                    path.write_text(
                        originals[path].replace("optional=true}", f"optional=true,{field}}}")
                    )
                with self.assertRaises(ValueError):
                    verify_paired_inputs(self.base, self.head, "model-update")
                for path, original in originals.items():
                    path.write_text(original)

    def test_same_version_checksum_rewrite_is_rejected(self):
        self.change("Cargo.lock", 'version="6.5.3"', 'version="6.5.1"')
        self.change("crates/engine/Cargo.toml", "=6.5.3", "=6.5.1")
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "model-update")

    def test_model_source_and_duplicate_versions_are_rejected(self):
        self.change("Cargo.lock", SOURCE, "git+https://example.org/alternate")
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "model-update")

    def test_additional_package_duplicate_model_and_malformed_checksum_are_rejected(self):
        lock = self.head / "Cargo.lock"
        original = lock.read_text()
        model = original.split("[[package]]")[1]
        for extra in [
            '\n[[package]]\nname="extra"\nversion="1.0.0"\n',
            "\n[[package]]" + model,
        ]:
            with self.subTest(extra=extra):
                lock.write_text(original + extra)
                with self.assertRaises(ValueError):
                    verify_paired_inputs(self.base, self.head, "model-update")
        lock.write_text(original.replace("b" * 64, "invalid-checksum"))
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "model-update")

    def test_missing_model_is_rejected(self):
        lock = self.head / "Cargo.lock"
        original = lock.read_text()
        prefix, first = original.split("[[package]]", 1)
        lock.write_text(prefix + "[[package]]" + first.split("[[package]]", 1)[1])
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "model-update")

    def test_missing_model_and_no_update_are_rejected(self):
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.base, "model-update")
        with self.assertRaises(ValueError):
            verify_paired_inputs(self.base, self.head, "unknown-policy")


if __name__ == "__main__":
    unittest.main()
