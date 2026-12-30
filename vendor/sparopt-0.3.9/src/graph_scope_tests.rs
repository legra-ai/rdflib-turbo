//! Which `GRAPH ?g` groups take their graph name into the patterns, and which are
//! evaluated for one graph at a time.
use crate::algebra::GraphPattern;
use spargebra::{Query, SparqlParser};

fn plan(group: &str) -> GraphPattern {
    let query = format!("PREFIX : <http://example/> SELECT * {{ {group} }}");
    let Query::Select { pattern, .. } = SparqlParser::new().parse_query(&query).unwrap() else {
        unreachable!()
    };
    GraphPattern::from(&pattern)
}

fn per_graph(group: &str) -> bool {
    format!("{:?}", plan(group)).contains("PerGraph")
}

#[cfg(not(feature = "per-graph-only"))]
#[test]
fn groups_with_the_same_answer_keep_one_scan_for_all_graphs() {
    for group in [
        "",
        "?s :p ?o",
        "?s :p+ ?o",
        "?s :p* ?o",
        "?g :title ?t . ?s :p ?o",
        "?g :title ?t OPTIONAL { ?g :date ?d } FILTER(?g != :x)",
        "?s :p ?o OPTIONAL { ?s :q ?z }",
        "?s :p ?o MINUS { ?s :q ?z }",
        "?s :p ?o FILTER NOT EXISTS { ?s :q ?z }",
        "{ ?s :p ?o } UNION { ?s :q ?o }",
        "?s :p ?o BIND(STR(?o) AS ?t) FILTER(?t != '')",
        "VALUES ?s { :a :b } ?s :p ?o",
        "VALUES (?g ?s) { (:g :a) (UNDEF :b) }",
        "SELECT DISTINCT ?o { ?s :p ?o }",
        "SELECT ?o (COUNT(*) AS ?c) { ?s :p ?o } GROUP BY ?o",
        "GRAPH ?h { ?s :p ?o }",
        "GRAPH :h { SELECT (COUNT(*) AS ?c) { ?s :p ?o } }",
    ] {
        assert!(!per_graph(&format!("GRAPH ?g {{ {group} }}")), "{group}");
    }
}

#[test]
fn groups_with_another_answer_are_evaluated_per_graph() {
    for group in [
        "FILTER(BOUND(?g))",
        "?s :p ?o FILTER(?g = :g)",
        "?s :p ?o BIND(?g AS ?n)",
        "?s :p ?o BIND(:x AS ?g)",
        "?s :p ?o OPTIONAL { ?s ?p ?g }",
        "?s :p ?o OPTIONAL { ?s :q ?z FILTER(?z != ?g) }",
        "?s :p ?o MINUS { ?x :p ?y }",
        "?s :p ?o MINUS { ?s :p ?g }",
        "?s :p ?o MINUS { OPTIONAL { ?s :p ?z } }",
        "?s :p ?o FILTER EXISTS { ?s ?q ?g }",
        "?s :p ?o FILTER EXISTS { ?s :q ?z MINUS { ?y :p ?w } }",
        "SELECT ?s { ?s :p ?g }",
        "SELECT ?s { ?s :p ?o } LIMIT 1",
        "SELECT ?s { ?s :p ?o } ORDER BY ?s OFFSET 1",
        "SELECT (COUNT(*) AS ?c) { ?s :p ?o }",
        "SELECT ?g (COUNT(*) AS ?c) { ?s :p ?g } GROUP BY ?g",
        "SELECT DISTINCT ?g ?s { ?s :p ?o OPTIONAL { ?s :q ?g } }",
        "SERVICE :endpoint { ?s :p ?g }",
        "GRAPH :h { ?s :p ?o FILTER(?g = :g) }",
    ] {
        assert!(per_graph(&format!("GRAPH ?g {{ {group} }}")), "{group}");
    }
}

#[test]
fn a_named_graph_has_to_exist_for_rows_that_need_no_triple() {
    for (group, check) in [
        ("?s :p ?o", false),
        ("?s :p ?o OPTIONAL { ?s :q ?z }", false),
        ("VALUES ?x { 1 }", true),
        ("SELECT (COUNT(*) AS ?c) { ?s :p ?o }", true),
        ("GRAPH :h { ?s :p ?o }", true),
        (":a :p* ?x", true),
    ] {
        let plan = format!("{:?}", plan(&format!("GRAPH :g {{ {group} }}")));
        assert_eq!(
            plan.contains("Graph { graph_name"),
            check,
            "{group}: {plan}"
        );
        assert!(!plan.contains("PerGraph"), "{group}");
    }
}

#[test]
fn a_filter_outside_the_group_selects_one_graph() {
    for query in [
        "GRAPH ?g { ?s :p ?o } FILTER(?g = :g)",
        "GRAPH ?g { ?s :p ?o } FILTER(:g = ?g && ?o != :x)",
        "?s :q ?o . GRAPH ?g { ?s :p ?o } FILTER(sameTerm(?g, :g))",
        "GRAPH ?g { ?s :p ?o MINUS { ?x :q ?y } } OPTIONAL { ?s :q ?z } FILTER(?g = :g)",
    ] {
        let plan = plan(query);
        let text = format!("{plan:?}");
        assert!(!text.contains("PerGraph"), "{query}: {text}");
        assert!(
            !text.contains(r#"graph_name: Some(Variable"#),
            "{query}: {text}"
        );
    }
    for query in [
        "GRAPH ?g { ?s :p ?o } FILTER(?g = :g || ?o = :x)",
        "GRAPH ?g { ?s :p ?o } FILTER(?g != :g)",
        "?s :p ?o OPTIONAL { GRAPH ?g { ?s :p ?o } } FILTER(?g = :g)",
    ] {
        let text = format!("{:?}", plan(query));
        assert!(
            text.contains("PerGraph") || text.contains(r#"graph_name: Some(Variable"#),
            "{query}: {text}"
        );
    }
}
