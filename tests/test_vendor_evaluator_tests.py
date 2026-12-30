"""Evaluator CI must exercise isolated feature modes and actual patched code."""

import importlib
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def runner(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1]))
    return importlib.import_module("scripts.vendor_evaluator_tests")


def test_actual_vendor_feature_modes_require_their_semantic_guards(runner, monkeypatch, tmp_path):
    (tmp_path / "Cargo.toml").write_text("[patch.crates-io]\n")
    calls = []

    def cargo(arguments, **kwargs):
        calls.append(arguments)
        return SimpleNamespace(stdout="\n".join(f"{name}: test" for name in runner.ALL_GUARDS))

    monkeypatch.setattr(runner.subprocess, "run", cargo)
    runner.run(tmp_path)
    assert len(calls) == 10
    for arguments in calls[1::2]:
        assert "--locked" in arguments and "--lib" in arguments
        assert "--no-default-features" in arguments and "--manifest-path" in arguments
        assert "-p" not in arguments
        assert str(tmp_path / "vendor/spareval-0.2.9/Cargo.toml") in arguments
    assert "--features" not in calls[1]
    assert calls[3][-1] == "exact-term-builtins,rdf-set-union"
    assert calls[5][-1] == "cached-query-plans,exact-term-builtins,rdf-set-union,sparql-12"
    assert calls[7][-1] == runner.ENGINE_FEATURES
    assert calls[9][-1] == f"{runner.ENGINE_FEATURES},sparopt/per-graph-only"


def test_optimizer_tests_run_and_must_contain_their_guards(runner, monkeypatch, tmp_path):
    (tmp_path / "Cargo.toml").write_text("[patch.crates-io]\n")
    calls = []
    names = list(runner.OPTIMIZER_GUARDS)

    def cargo(arguments, **kwargs):
        calls.append(arguments)
        return SimpleNamespace(stdout="\n".join(f"{name}: test" for name in names))

    monkeypatch.setattr(runner.subprocess, "run", cargo)
    runner.run_optimizer(tmp_path)
    assert len(calls) == 2
    assert calls[1][-3:] == ["--package", "sparopt", "--lib"]
    names.pop()
    with pytest.raises(RuntimeError, match="Missing optimizer regressions"):
        runner.run_optimizer(tmp_path)


def test_missing_mode_specific_guard_fails_before_tests(runner, monkeypatch, tmp_path):
    (tmp_path / "Cargo.toml").write_text("[patch.crates-io]\n")
    calls = []

    def cargo(arguments, **kwargs):
        calls.append(arguments)
        names = [name for name in runner.ALL_GUARDS if "upstream_terms_default" not in name]
        return SimpleNamespace(stdout="\n".join(f"{name}: test" for name in names))

    monkeypatch.setattr(runner.subprocess, "run", cargo)
    with pytest.raises(RuntimeError, match="Missing evaluator regressions"):
        runner.run(tmp_path)
    assert len(calls) == 1


def test_explicit_inference_heads_are_mandatory_in_every_feature_profile(runner):
    expected = {
        "inference_construct_stats_tests::inference_construct_explanation_retains_positive_strict_body_work",
        "inference_construct_stats_tests::inference_construct_explanation_keeps_empty_construct_distinct_from_wrong_form",
        "inference_construct_tests::inference_construct_retains_all_roles_without_widening_default_construct",
        "inference_construct_tests::inference_construct_shares_constant_variable_ids_and_rejects_unbound_heads",
        "inference_construct_tests::inference_construct_generated_blank_labels_stay_per_solution_with_literal_predicates",
        "inference_construct_tests::inference_construct_explicitly_refuses_select_ask_and_describe",
        "inference_construct_tests::inference_construct_empty_valid_graph_is_not_a_query_form_error",
        "inference_construct_tests::inference_construct_propagates_source_and_externalization_errors",
        "inference_construct_tests::inference_construct_preserves_strict_row_order_constants_and_generated_node_policy",
    }
    assert expected <= set(runner.GUARDS)
    assert (
        "inference_construct_tests::inference_construct_retains_quoted_roles_and_propagates_nested_template_errors"
        in runner.ALL_GUARDS
    )


def test_optional_unique_union_contracts_keep_feature_specific_error_guard(runner):
    assert {
        "dataset::default_union_tests::supplied_union_error_propagates_without_reading_generic_rows",
        "dataset::default_union_tests::absent_union_capability_and_disabled_feature_preserve_existing_generic_semantics",
        "dataset::default_union_tests::single_default_and_selected_graphs_do_not_invoke_union_capability",
    } <= set(runner.ALL_GUARDS)
    assert runner.UNION_ERROR_GUARD not in runner.GUARDS


def test_mode_guards_match_actual_compiled_inventory(runner, monkeypatch, tmp_path):
    import json

    (tmp_path / "Cargo.toml").write_text("[patch.crates-io]\n")
    actual = json.loads(
        (Path(__file__).parent / "fixtures/native_union_test_inventory.json").read_text()
    )
    executed = []

    def cargo(arguments, **kwargs):
        key = "evaluator_default"
        if "--features" in arguments:
            features = arguments[arguments.index("--features") + 1]
            key = "evaluator_rdf12" if "sparql-12" in features else "evaluator_exact"
        if "--list" not in arguments:
            executed.append(key)
        return SimpleNamespace(stdout="\n".join(f"{name}: test" for name in actual[key]))

    monkeypatch.setattr(runner.subprocess, "run", cargo)
    runner.run(tmp_path)
    assert executed == [
        "evaluator_default",
        "evaluator_exact",
        "evaluator_rdf12",
        "evaluator_rdf12",
        "evaluator_rdf12",
    ]
