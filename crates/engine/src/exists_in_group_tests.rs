//! What a join gives to a group with an EXISTS that it runs for every row before it.
//!
//! These tests are here and not in sparopt, because this crate turns the loop on, as the wheel does.

use oxigraph::model::Variable;
use spargebra::{Query, SparqlParser};
use sparopt::Optimizer;
use sparopt::algebra::GraphPattern;

const WHOLE_ROW: &str = "the whole row";

/// For each loop of the plan: the variables whose values the right side gets.
fn given(pattern: &str, known: &[&str]) -> Vec<String> {
    let query = format!("PREFIX : <urn:> SELECT * {{ {pattern} }}");
    let Query::Select { pattern, .. } = SparqlParser::new().parse_query(&query).unwrap() else {
        panic!("expected SELECT")
    };
    let plan = Optimizer::optimize_graph_pattern_with_bound_variables(
        GraphPattern::from(&pattern),
        known.iter().map(|name| Variable::new_unchecked(*name)),
    );
    let mut loops = Vec::new();
    visit(&plan, &mut loops);
    loops
}

fn visit(plan: &GraphPattern, loops: &mut Vec<String>) {
    match plan {
        GraphPattern::Lateral { left, right } => {
            visit(left, loops);
            // OPTIONAL is a loop over a left join of nothing and the group.
            let group = match &**right {
                GraphPattern::LeftJoin { right, .. } => right,
                _ => right,
            };
            loops.push(if let GraphPattern::Project { variables, .. } = &**group {
                let mut names: Vec<_> = variables.iter().map(ToString::to_string).collect();
                names.sort();
                names.join(" ")
            } else {
                WHOLE_ROW.to_owned()
            });
            visit(right, loops);
        }
        GraphPattern::Join { left, right, .. } | GraphPattern::LeftJoin { left, right, .. } => {
            visit(left, loops);
            visit(right, loops);
        }
        GraphPattern::Union { inner } => inner.iter().for_each(|plan| visit(plan, loops)),
        GraphPattern::Project { inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. } => visit(inner, loops),
        _ => (),
    }
}

/// The group in a join and in OPTIONAL.
fn around(group: &str) -> [String; 2] {
    [
        format!("?y :q ?k . {{ {group} }}"),
        format!("?y :q ?k OPTIONAL {{ {{ {group} }} }}"),
    ]
}

#[test]
fn a_group_whose_exists_uses_an_outer_variable_only_gets_its_own_variables() {
    for (exists, own) in [
        ("FILTER EXISTS { ?w :t ?y }", "?k ?z"),
        ("FILTER NOT EXISTS { ?w :t ?y }", "?k ?z"),
        (
            "FILTER NOT EXISTS { ?w :t ?v FILTER NOT EXISTS { ?w :t ?y } }",
            "?k ?z",
        ),
        ("BIND(EXISTS { ?w :t ?y } AS ?e)", "?e ?k ?z"),
    ] {
        for pattern in around(&format!("?z :r ?k . {exists}")) {
            assert_eq!(given(&pattern, &[]), [own], "{pattern}");
        }
    }
}

#[test]
fn a_group_whose_exists_only_uses_its_own_variables_gets_the_whole_row() {
    for exists in [
        "FILTER EXISTS { ?w :t ?z }",
        "FILTER NOT EXISTS { ?z :t ?k }",
        "FILTER NOT EXISTS { ?w :t ?v }",
        "FILTER NOT EXISTS { ?w :t ?z FILTER NOT EXISTS { ?w :t ?k } }",
        "BIND(EXISTS { ?z :t ?k } AS ?e)",
    ] {
        for pattern in around(&format!("?z :r ?k . {exists}")) {
            assert_eq!(given(&pattern, &[]), [WHOLE_ROW], "{pattern}");
        }
    }
}

#[test]
fn a_filter_of_optional_itself_sees_the_row_before_it() {
    // It is the condition of the join (SPARQL 1.1, 18.2.2.6).
    let pattern = "?y :q ?k OPTIONAL { ?z :r ?k . FILTER NOT EXISTS { ?w :t ?y } }";
    assert_eq!(given(pattern, &[]), [WHOLE_ROW]);
}

#[test]
fn this_is_known_in_a_constraint_but_not_in_a_target() {
    let pattern = "?this :q ?k . { ?z :r ?k . FILTER NOT EXISTS { ?this :t ?z } }";
    assert_eq!(given(pattern, &["this"]), [WHOLE_ROW]);
    assert_eq!(given(pattern, &[]), ["?k ?z"]);
    let pattern = "$this :s ?k . ?y :q ?k . { ?z :r ?k . FILTER EXISTS { $this :t ?y } }";
    assert_eq!(given(pattern, &["this"]), [WHOLE_ROW, "?k ?this ?z"]);
}

#[test]
fn these_groups_are_evaluated_once() {
    let no_loop: [&str; 0] = [];
    for group in [
        // It may give the value itself, so hiding it is not enough.
        "{ ?z :r ?k } UNION { ?y :r ?k } FILTER EXISTS { ?w :t ?y }",
        // A condition on an outer variable never had a loop.
        "?z :r ?k . FILTER NOT EXISTS { ?w :t ?v FILTER(?v = ?y) }",
    ] {
        for pattern in around(group) {
            assert_eq!(given(&pattern, &[]), no_loop, "{pattern}");
        }
    }
}
