"""Test actual evaluator code with independently selected feature configurations."""

import subprocess
from pathlib import Path

from scripts.vendor_memory_tests import patch_arguments

GENERALIZED_GUARDS = (
    "dataset::default_union_tests::absent_union_capability_and_disabled_feature_preserve_existing_generic_semantics",
    "dataset::default_union_tests::single_default_and_selected_graphs_do_not_invoke_union_capability",
    "dataset::generalized_tests::generalized_adapter_retains_all_roles_masks_and_exact_graph_kinds",
    "dataset::generalized_tests::generalized_adapter_borrows_long_terms_after_temporary_patterns_drop",
    "dataset::generalized_tests::generalized_adapter_graph_names_borrow_and_reject_non_graph_terms",
    "dataset::generalized_tests::generalized_select_ask_join_full_terms_while_construct_stays_strict",
    "dataset::generalized_query_tests::generalized_scoped_callbacks_keep_common_rare_and_graph_term_roles",
    "dataset::generalized_query_tests::generalized_source_errors_are_not_empty_results",
    "dataset::generalized_query_tests::generalized_construct_constants_and_generated_blanks_do_not_internalize_new_nodes",
)

GUARDS = (
    *GENERALIZED_GUARDS,
    "exists_subquery_tests::a_condition_sees_the_outer_value_unless_rdflib_is_asked_for",
    "exists_subquery_tests::a_condition_sees_an_outer_value_that_the_subquery_returns",
    "exists_subquery_tests::a_group_uses_the_outer_value",
    "exists_subquery_tests::a_pattern_in_the_subquery_uses_the_outer_value",
    "exists_subquery_tests::a_subquery_outside_exists_does_not_see_the_row",
    "exists_subquery_tests::a_substituted_variable_still_has_its_value",
    "exists_subquery_tests::a_value_that_the_subquery_gives_itself_must_fit",
    "exists_subquery_tests::minus_only_shares_what_both_sides_use",
    "exists_subquery_tests::nested_subqueries_use_the_outer_value",
    "exists_subquery_tests::queries_in_the_order_of_rdflib_answer_as_before",
    "inference_construct_stats_tests::inference_construct_explanation_retains_positive_strict_body_work",
    "inference_construct_stats_tests::inference_construct_explanation_keeps_empty_construct_distinct_from_wrong_form",
    "inference_construct_tests::inference_construct_retains_all_roles_without_widening_default_construct",
    "inference_construct_tests::inference_construct_shares_constant_variable_ids_and_rejects_unbound_heads",
    "inference_construct_tests::inference_construct_generated_blank_labels_stay_per_solution_with_literal_predicates",
    "inference_construct_tests::inference_construct_explicitly_refuses_select_ask_and_describe",
    "inference_construct_tests::inference_construct_empty_valid_graph_is_not_a_query_form_error",
    "inference_construct_tests::inference_construct_propagates_source_and_externalization_errors",
    "inference_construct_tests::inference_construct_preserves_strict_row_order_constants_and_generated_node_policy",
    "join_tests::a_nested_group_with_another_value_gives_no_row",
    "join_tests::a_value_from_outside_an_optional_or_minus_is_not_compared_in_it",
    "join_tests::a_value_of_the_outer_row_does_not_make_minus_remove_more_after_a_comparison",
    "join_tests::an_error_of_the_nested_group_is_not_dropped",
    "join_tests::an_optional_of_a_nested_group_keeps_the_initial_values",
    "join_tests::an_unused_initial_value_does_not_make_minus_remove_more_after_a_comparison",
    "join_tests::an_update_evaluates_a_nested_group_without_the_outer_row",
    "join_tests::minus_in_a_subquery_that_sees_the_outer_row_does_not_remove_more",
    "join_tests::minus_in_optional_compares_with_the_nested_value_and_not_with_the_outer_one",
    "join_tests::minus_in_optional_does_not_see_the_outer_value_in_an_expression",
    "join_tests::minus_in_optional_finds_the_rows_of_every_graph",
    "order_tests::booleans_are_ordered_false_before_true",
    "order_tests::comparisons_with_nan_are_false_and_not_errors",
    "order_tests::ordering_and_extremes_put_booleans_before_numbers_and_strings",
    "order_tests::ordering_of_mixed_types_is_a_total_order",
    "order_tests::the_direct_comparison_of_two_literals_gives_the_general_order",
    "order_tests::numbers_beyond_the_fixed_size_types_compare_and_calculate_by_value",
    "order_tests::extremes_and_samples_keep_the_term",
    "order_tests::group_concat_joins_the_text_of_every_value",
    "order_tests::aggregates_leave_out_missing_values_but_no_errors",
    "order_tests::tagged_texts_are_conditions_and_terms_without_order_are_errors",
    "order_tests::a_substring_can_start_or_end_beyond_the_fixed_size_integers",
    "order_tests::constructors_accept_what_rdflib_accepts",
    "path_tests::a_fixed_term_reaches_itself_without_being_in_the_graph",
    "path_tests::variables_start_at_the_nodes_of_the_graph",
    "path_tests::a_fixed_term_reaches_itself_in_every_named_graph",
    "path_tests::exists_puts_the_outer_row_into_a_path",
    "path_tests::a_graph_that_does_not_exist_has_no_paths",
    "path_tests::a_substituted_variable_reaches_itself_like_a_term",
    "construct_cache::tests::compact_result_identities_halve_actual_requested_key_storage",
    "construct_cache::tests::construct_cache_preserves_all_positions_and_clear_reuse",
    "construct_cache::tests::wide_result_identities_never_alias_small_keys_in_any_position",
    "construct_tests::construct_internal_dedup_keeps_exact_literal_identity_and_mixed_templates",
    "construct_tests::construct_internal_dedup_rejects_invalid_positions_and_unbound_values",
    "construct_tests::construct_internal_dedup_keeps_template_blank_nodes_per_solution",
    "construct_tests::construct_constants_and_generated_blanks_do_not_require_internalization",
    "dataset::scope_tests::graph_modes_and_all_term_masks_preserve_exact_results",
    "dataset::scope_tests::owned_call_patterns_can_drop_before_results_are_consumed",
    "dataset::scope_tests::invalid_statement_positions_stay_empty",
    "per_graph_tests::every_group_is_evaluated_for_each_named_graph",
    "per_graph_tests::a_bound_name_and_a_limit_leave_the_other_graphs_unread",
    "per_graph_tests::a_subquery_in_exists_uses_the_values_and_the_graph_of_its_row",
    "per_graph_tests::the_check_for_a_graph_does_not_bring_back_a_given_value",
    "per_graph_tests::minus_shares_neither_the_graph_name_nor_what_its_caller_excludes",
)
DEFAULT_GUARD = "tests::custom_function_upstream_terms_default"
UNION_ERROR_GUARD = (
    "dataset::default_union_tests::supplied_union_error_propagates_without_reading_generic_rows"
)
EXACT_GUARD = "tests::custom_function_exact_terms_opt_in"
RDF12_GUARD = "construct_tests::construct_quoted_triples_keep_nested_and_directional_identity"
# bounded: the fixed critical regression inventory, independent of input RDF size.
GENERALIZED_RDF12_GUARD = "dataset::generalized_query_tests::generalized_quoted_roles_and_directional_literals_remain_borrowed"
PLAN_CACHE_GUARD = (
    "plan_cache::tests::a_plan_keeps_what_minus_does_not_share_and_is_not_reused_without_it"
)
INFERENCE_RDF12_GUARD = "inference_construct_tests::inference_construct_retains_quoted_roles_and_propagates_nested_template_errors"
ALL_GUARDS = (
    *GUARDS,
    DEFAULT_GUARD,
    EXACT_GUARD,
    UNION_ERROR_GUARD,
    RDF12_GUARD,
    GENERALIZED_RDF12_GUARD,
    INFERENCE_RDF12_GUARD,
    PLAN_CACHE_GUARD,
)


# The engine's features, then the same with every GRAPH group evaluated per graph.
ENGINE_FEATURES = "exact-term-builtins,rdf-set-union,sparql-12,sep-0006,cached-query-plans"
OPTIMIZER_GUARDS = (
    "graph_scope_tests::groups_with_another_answer_are_evaluated_per_graph",
    "graph_scope_tests::a_named_graph_has_to_exist_for_rows_that_need_no_triple",
    "graph_scope_tests::a_filter_outside_the_group_selects_one_graph",
)


def run_optimizer(root):
    """The optimizer is not a workspace of its own, so the evaluator's manifest runs it."""
    arguments = [
        "cargo",
        *patch_arguments(root),
        "test",
        "--locked",
        "--manifest-path",
        str(root / "vendor/spareval-0.2.9/Cargo.toml"),
        "--package",
        "sparopt",
        "--lib",
    ]
    listing = subprocess.run(
        [*arguments, "--", "--list"], cwd=root, check=True, stdout=subprocess.PIPE, text=True
    ).stdout
    available = {
        line.removesuffix(": test") for line in listing.splitlines() if line.endswith(": test")
    }
    if missing := set(OPTIMIZER_GUARDS) - available:
        raise RuntimeError(f"Missing optimizer regressions: {sorted(missing)}")
    subprocess.run(arguments, cwd=root, check=True)


def run(root):
    modes = (
        (None, (DEFAULT_GUARD,)),
        (
            "exact-term-builtins,rdf-set-union",
            (
                EXACT_GUARD,
                UNION_ERROR_GUARD,
            ),
        ),
        (
            "cached-query-plans,exact-term-builtins,rdf-set-union,sparql-12",
            (
                EXACT_GUARD,
                UNION_ERROR_GUARD,
                RDF12_GUARD,
                GENERALIZED_RDF12_GUARD,
                INFERENCE_RDF12_GUARD,
                PLAN_CACHE_GUARD,
            ),
        ),
        (ENGINE_FEATURES, (EXACT_GUARD, UNION_ERROR_GUARD, RDF12_GUARD)),
        (f"{ENGINE_FEATURES},sparopt/per-graph-only", (EXACT_GUARD, UNION_ERROR_GUARD)),
    )
    for features, guards in modes:
        arguments = [
            "cargo",
            *patch_arguments(root),
            "test",
            "--locked",
            "--manifest-path",
            str(root / "vendor/spareval-0.2.9/Cargo.toml"),
            "--no-default-features",
            "--lib",
        ]
        if features:
            arguments.extend(["--features", features])
        listing = subprocess.run(
            [*arguments, "--", "--list"], cwd=root, check=True, stdout=subprocess.PIPE, text=True
        ).stdout
        available = {
            line.removesuffix(": test") for line in listing.splitlines() if line.endswith(": test")
        }
        missing = set((*GUARDS, *guards)) - available
        if missing:
            raise RuntimeError(f"Missing evaluator regressions: {sorted(missing)}")
        subprocess.run(arguments, cwd=root, check=True)


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[1]
    run(root)
    run_optimizer(root)
