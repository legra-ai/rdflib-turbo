PYTHON ?= 3.13

# Differential targets compare with the real rdflib, owlrl and pySHACL: turn the
# turbo import aliases off (ADR 0081). Alias tests turn them on explicitly.
export RDFLIB_TURBO_ALIAS := 0
export OWLRL_TURBO_ALIAS := 0
export PYSHACL_TURBO_ALIAS := 0
.PHONY: dev check test build

dev:
	uv sync --locked --extra test --python $(PYTHON) --reinstall-package rdflib-turbo

check: test
	./scripts/fmt.sh --check
	cargo clippy --locked -- -D warnings
	uv run --project tools/dev --locked --only-group dev ruff check python tests scripts
	uv run --project tools/dev --locked --only-group dev ruff format --check python tests scripts

test: test-build-metadata
	uv run --locked --extra test pytest tests -q --cov=rdflib_turbo --cov=rdflib_turbo_alias --cov-branch --cov-fail-under=100

.PHONY: test-build-metadata
test-build-metadata:
	cargo test --locked --manifest-path tests/build-metadata/Cargo.toml

build:
	uv build

.PHONY: benchmark-companions
.PHONY: test-rust-coverage
test-rust-coverage:
	uv run --no-project --python 3.13 python scripts/native_coverage.py --owlrl-source ../owlrl-turbo

benchmark-companions:
	$(MAKE) -C ../pyshacl-turbo benchmark-companions

.PHONY: test-memory-storage test-store-contract test-store-bridge
test-store-bridge:
	cargo test --locked --manifest-path crates/store-bridge/Cargo.toml
	cargo test --locked --manifest-path crates/store-bridge/Cargo.toml --features rdf-12
	cargo clippy --locked --manifest-path crates/store-bridge/Cargo.toml --lib --tests --all-features -- -D warnings
	cargo +$$(cat rustfmt-toolchain) fmt --manifest-path crates/store-bridge/Cargo.toml -- --check

test-memory-storage:
	uv run --no-project python scripts/vendor_memory_tests.py

test-store-contract: test-memory-storage test-store-bridge
	uv run --no-project python vendor/oxrocksdb-sys-0.5.13/patch-tests/thread_table_identity.py
	cargo test --locked --lib store_tests
	cargo test --locked --manifest-path tests/store-contract/Cargo.toml --no-default-features
	cargo test --locked --manifest-path tests/store-contract/Cargo.toml --features rdf-12,persistence
	cargo test --locked -p turbo-store
	cargo test --locked -p turbo-store --features rdf-12
