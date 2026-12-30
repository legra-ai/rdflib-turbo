//! Before which patterns the planner puts a condition with a subquery in EXISTS.
//!
//! The subquery can use a variable that it doesn't return, and that only a later pattern gives.

use oxigraph::model::Variable;
use spargebra::{Query, SparqlParser};
use sparopt::Optimizer;
use sparopt::algebra::GraphPattern;

/// The predicates of the patterns under each condition of the plan, from the outside in.
fn conditions(pattern: &str, known: &[&str]) -> Vec<String> {
    let query = format!("PREFIX : <urn:> SELECT * {{ {pattern} }}");
    let Query::Select { pattern, .. } = SparqlParser::new().parse_query(&query).unwrap() else {
        panic!("expected SELECT")
    };
    let plan = Optimizer::optimize_graph_pattern_with_bound_variables(
        GraphPattern::from(&pattern),
        known.iter().map(|name| Variable::new_unchecked(*name)),
    );
    let mut found = Vec::new();
    visit(&plan, &mut found);
    found
}

fn visit(plan: &GraphPattern, found: &mut Vec<String>) {
    match plan {
        GraphPattern::Filter { inner, .. } => {
            let mut names = Vec::new();
            predicates(inner, &mut names);
            names.sort();
            found.push(names.join(" "));
            visit(inner, found);
        }
        GraphPattern::Lateral { left, right }
        | GraphPattern::Join { left, right, .. }
        | GraphPattern::LeftJoin { left, right, .. } => {
            visit(left, found);
            visit(right, found);
        }
        GraphPattern::Project { inner, .. } | GraphPattern::Extend { inner, .. } => {
            visit(inner, found);
        }
        GraphPattern::PerGraph { inner, .. } => visit(inner, found),
        _ => (),
    }
}

fn predicates(plan: &GraphPattern, names: &mut Vec<String>) {
    match plan {
        GraphPattern::QuadPattern { predicate, .. } => {
            names.push(predicate.to_string().replace("<urn:", "").replace('>', ""));
        }
        GraphPattern::Lateral { left, right }
        | GraphPattern::Join { left, right, .. }
        | GraphPattern::LeftJoin { left, right, .. } => {
            predicates(left, names);
            predicates(right, names);
        }
        GraphPattern::Project { inner, .. }
        | GraphPattern::Filter { inner, .. }
        | GraphPattern::PerGraph { inner, .. }
        | GraphPattern::Extend { inner, .. } => predicates(inner, names),
        _ => (),
    }
}

#[test]
fn a_condition_waits_for_a_value_that_its_subquery_does_not_return() {
    for subquery in [
        "SELECT ?s { ?o :left ?y }",
        "SELECT ?s { ?o :left ?y } GROUP BY ?s",
        "SELECT ?s { ?x :left ?y } GROUP BY ?s HAVING(SAMPLE(?o) = 1)",
        "SELECT ?s { ?s :left ?y } ORDER BY (?y = ?o) LIMIT 1",
        "SELECT ?s { ?s :left ?y FILTER EXISTS { SELECT ?s { ?o :left ?y } } }",
    ] {
        for (outer, under) in [
            ("?s :t :D . ?s :q ?o", "q t"),
            ("?s :t :D OPTIONAL { ?s :q ?o }", "q t"),
            ("?s :t :D . ?s :q ?r BIND(?r AS ?o)", "q t"),
            // The second pattern gives everything that the condition uses.
            ("?s :t :D . { SELECT ?s ?o { ?s :q ?o } }", "q"),
        ] {
            let pattern = format!("{outer} FILTER EXISTS {{ {subquery} }}");
            assert_eq!(conditions(&pattern, &[]), [under], "{pattern}");
        }
    }
}

#[test]
fn a_condition_waits_for_its_values_inside_and_outside_a_graph_group() {
    // LIMIT makes the group one that is evaluated for each graph.
    for limit in ["", "LIMIT 1"] {
        let subquery = format!("SELECT ?s {{ ?o :left ?y }} {limit}");
        for (pattern, under) in [
            (
                format!("GRAPH ?g {{ ?s :t :D . ?s :q ?o FILTER EXISTS {{ {subquery} }} }}"),
                "q t",
            ),
            (
                format!(
                    "GRAPH ?g {{ ?s :t :D . ?s :q ?o }} \
                     FILTER EXISTS {{ GRAPH ?g {{ {subquery} }} }}"
                ),
                "q t",
            ),
            // The name of the graph is such a value too.
            (
                format!(
                    "?s :t :D . ?s :q ?g FILTER EXISTS {{ SELECT ?s {{ GRAPH ?g {{ \
                     SELECT ?s {{ ?x :left ?y }} {limit} }} }} }}"
                ),
                "q t",
            ),
        ] {
            assert_eq!(conditions(&pattern, &[]), [under], "{pattern}");
        }
    }
}

#[test]
fn a_condition_does_not_wait_for_a_pattern_that_gives_it_nothing() {
    let exists = "FILTER EXISTS { SELECT ?s { ?s :left ?y } }";
    let pattern = format!("?s :t :D . ?s :q ?o {exists}");
    assert_eq!(conditions(&pattern, &[]), ["t"]);
    let pattern = format!("?s :t :D OPTIONAL {{ ?s :q ?o }} {exists}");
    assert_eq!(conditions(&pattern, &[]), ["t"]);
    // Every pattern has a value that is known from the start.
    let pattern = "?s :t :D . ?s :q ?o FILTER EXISTS { SELECT ?s { ?this :left ?s } }";
    assert_eq!(conditions(pattern, &["this"]), ["t"]);
}

#[test]
fn a_condition_stays_outside_a_subquery_that_has_its_variable_for_itself() {
    let exists = "FILTER EXISTS { SELECT ?s { ?o :left ?y } }";
    let subquery = |inner: &str| format!("{{ SELECT ?s {{ {inner} }} }} {exists}");
    // The patterns under it are the same, so look at what is around the condition.
    for (inner, moves) in [
        ("?s :q ?o", false),
        ("?s :q ?r", true),
        // What a deeper subquery returns counts, also through two levels. What it hides doesn't.
        ("{ SELECT ?s ?o { ?s :q ?o } }", false),
        ("{ SELECT ?s ?o { { SELECT ?s ?o { ?s :q ?o } } } }", false),
        ("{ SELECT ?s { ?s :q ?o } }", true),
    ] {
        let query = format!("PREFIX : <urn:> SELECT * {{ {} }}", subquery(inner));
        let Query::Select { pattern, .. } = SparqlParser::new().parse_query(&query).unwrap() else {
            panic!("expected SELECT")
        };
        let plan = Optimizer::optimize_graph_pattern(GraphPattern::from(&pattern));
        let GraphPattern::Project { inner: plan, .. } = plan else {
            panic!("expected the projection of SELECT *")
        };
        assert_eq!(
            matches!(*plan, GraphPattern::Project { .. }),
            moves,
            "{plan:?}"
        );
    }
}

#[test]
fn a_condition_of_optional_waits_for_a_value_from_before_it() {
    // It can't be evaluated in the group alone, but it can in a loop, where the group sees ?o.
    for exists in ["EXISTS", "NOT EXISTS"] {
        let pattern = format!(
            "?s :q ?o OPTIONAL {{ ?z :t ?w . FILTER {exists} {{ SELECT ?z {{ ?o :left ?y }} }} }}"
        );
        let none: [&str; 0] = [];
        assert_eq!(conditions(&pattern, &[]), none, "{pattern}");
    }
}
