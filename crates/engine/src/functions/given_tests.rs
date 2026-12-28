use super::*;

/// The projections of a query, outermost first, after its variables `$g` and `$h` were given.
/// The names in each are sorted.
fn projections(text: &str) -> Vec<String> {
    let given = ["g", "h"].map(Variable::new_unchecked);
    let mut query = parse(text, &given).unwrap();
    project_bindings(&mut query, &given);
    query
        .to_sse()
        .split("(project (")
        .skip(1)
        .map(|rest| {
            let mut names: Vec<_> = rest[..rest.find(')').unwrap()].split(' ').collect();
            names.sort_unstable();
            names.join(" ")
        })
        .collect()
}

#[test]
fn every_scope_receives_the_given_variables() {
    let sub = "{ SELECT ?n WHERE { ?s ?p ?n } }";
    for (scopes, body) in [
        (2, sub.to_owned()),
        (3, format!("{{ {sub} }} UNION {{ {sub} }}")),
        (3, format!("{sub} MINUS {sub}")),
        (2, format!("?s ?p ?o OPTIONAL {{ {sub} }}")),
        (2, format!("GRAPH ?g2 {{ {sub} }}")),
        (2, format!("GRAPH $g {{ {sub} }}")),
        (2, format!("?a ?b/?c ?d {sub}").replace("?b/?c", "<urn:b>+")),
        (3, "{ SELECT ?n WHERE { { SELECT DISTINCT ?n WHERE { ?s ?p ?n } LIMIT 1 } } }".into()),
        (2, "{ SELECT REDUCED ?n WHERE { ?s ?p ?n } ORDER BY ?n DESC(?s) }".into()),
        (2, "{ SELECT (COUNT(?x) AS ?n) (COUNT(*) AS ?m) WHERE { ?s ?p ?x } HAVING (COUNT(?x) > $g) }".into()),
        (2, "{ SELECT ?n WHERE { VALUES $g { 1 } ?s ?p ?n } }".into()),
    ] {
        let found = projections(&format!("SELECT ?n WHERE {{ {body} }}"));
        assert_eq!(found.len(), scopes, "{body}");
        assert!(
            found.iter().all(|list| list.contains("?g ?h")),
            "{body}: {found:?}"
        );
    }
}

#[test]
fn subqueries_in_expressions_receive_them_too() {
    let sub = "EXISTS { SELECT ?n WHERE { ?s ?p ?n } }";
    for expression in [
        sub.to_owned(),
        format!("!({sub} || ?a = 1) && ?a < 2"),
        format!("?a > 1 || ?a <= 2 || ?a >= 3 || sameTerm(?a, {sub})"),
        format!("(?a + 1 - 2) * 3 / {sub} != 4"),
        format!("{sub} IN (1, ?a)"),
        format!("1 IN (<urn:a>, {sub})"),
        format!("+?a = -?a || {sub}"),
        format!("IF({sub}, BOUND(?a), 1)"),
        format!("COALESCE(?a, {sub})"),
        format!("STR({sub}) = \"true\""),
    ] {
        for query in [
            format!("SELECT ?n WHERE {{ ?a ?p ?n FILTER ({expression}) }}"),
            format!("SELECT ?n WHERE {{ ?a ?p ?n BIND ({expression} AS ?b) }}"),
            format!("SELECT ?n WHERE {{ ?a ?p ?n }} ORDER BY DESC({expression})"),
            format!("SELECT ?n WHERE {{ ?n ?p ?a OPTIONAL {{ ?n ?q ?a FILTER ({expression}) }} }}"),
            format!("SELECT (COUNT({expression}) AS ?n) WHERE {{ ?a ?p ?b }}"),
        ] {
            let found = projections(&query);
            assert_eq!(found.len(), 2, "{query}");
            assert!(
                found.iter().all(|list| list.contains("?g ?h")),
                "{query}: {found:?}"
            );
        }
    }
}

#[test]
fn a_scope_keeps_a_name_that_it_assigns() {
    for (body, expected) in [
        ("SELECT ?n WHERE { ?s ?p ?n BIND (1 AS ?g) }", "?h ?n"),
        (
            "SELECT ?n (COUNT(?x) AS ?g) WHERE { ?n ?p ?x } GROUP BY ?n",
            "?g ?h ?n",
        ),
        (
            "SELECT ?n WHERE { { ?s ?p ?n } UNION { ?s ?p ?n BIND (1 AS ?h) } }",
            "?g ?n",
        ),
        (
            "SELECT ?n WHERE { ?s ?p ?n OPTIONAL { BIND (1 AS ?h) } }",
            "?g ?n",
        ),
        (
            "SELECT ?n WHERE { ?s ?p ?n GRAPH ?s { ?s ?p ?n BIND (1 AS ?h) } FILTER (?n > 1) }",
            "?g ?n",
        ),
        (
            "SELECT ?n WHERE { { SELECT DISTINCT ?n (1 AS ?h) WHERE { ?s ?p ?n } ORDER BY ?n LIMIT 1 } }",
            "?g ?n",
        ),
        ("SELECT ?n WHERE { SERVICE ?g { ?s ?p ?n } }", "?h ?n"),
        // The name in the inner scope is another variable, because that scope does not return it.
        (
            "SELECT ?n WHERE { { SELECT ?n WHERE { ?s ?p ?n BIND (1 AS ?h) } } }",
            "?g ?h ?n",
        ),
        (
            "SELECT ?n WHERE { ?s ?p ?n MINUS { ?s ?p ?n BIND (1 AS ?h) } }",
            "?g ?h ?n",
        ),
    ] {
        let found = projections(&format!("SELECT ?n WHERE {{ {{ {body} }} }}"));
        assert_eq!(found[0], "?g ?h ?n", "{body}");
        assert_eq!(found[1], expected, "{body}");
    }
}

#[test]
fn a_given_variable_needs_no_group() {
    let given = [Variable::new_unchecked("g")];
    let text = "SELECT ?s (MIN(?o) + $g AS ?n) WHERE { ?s ?p ?o } GROUP BY ?s";
    assert!(parse(text, &[]).is_err());
    assert!(parse(text, &given).is_ok());
    assert!(parse("SELECT (COUNT(?o) AS ?g) WHERE { ?s ?p ?o }", &given).is_ok());
    assert!(parse("SELECT nothing", &given).is_err());
}

/// The given variables that `MINUS` does not count as shared.
fn unshared(body: &str) -> String {
    let given = ["g", "h"].map(Variable::new_unchecked);
    let text = format!("SELECT ?n WHERE {{ {body} }}");
    let mut query = parse(&text, &given).unwrap();
    project_bindings(&mut query, &given);
    let Query::Select { mut pattern, .. } = query else {
        unreachable!()
    };
    loop {
        pattern = match pattern {
            GraphPattern::Minus { unshared, .. } => {
                let names: Vec<_> = unshared.iter().map(Variable::to_string).collect();
                return names.join(" ");
            }
            GraphPattern::Project { inner, .. } | GraphPattern::Filter { inner, .. } => *inner,
            other => panic!("{other:?}"),
        };
    }
}

#[test]
fn minus_shares_what_both_sides_have() {
    let sub = "{ SELECT ?n WHERE { ?s ?p ?n } }";
    for (expected, body) in [
        ("", "?s ?p ?n MINUS { ?s ?q ?n }".to_owned()),
        ("", "MINUS { ?s ?q ?n }".to_owned()),
        ("?g ?h", format!("?s ?p ?n MINUS {sub}")),
        ("?g ?h", format!("{sub} MINUS {{ ?s ?p ?n }}")),
        (
            "?g ?h",
            format!("?s ?p ?n MINUS {{ {sub} FILTER (?n > $g) }}"),
        ),
        ("?g ?h", format!("?s ?p ?n MINUS {{ {sub} {sub} }}")),
        (
            "?g ?h",
            format!("?s ?p ?n MINUS {{ SELECT ?g WHERE {{ {sub} }} }}"),
        ),
        (
            "?h",
            "?s ?p ?n MINUS { SELECT ?g WHERE { ?s ?p ?n } }".to_owned(),
        ),
        (
            "?h",
            format!("?s ?p ?n MINUS {{ SELECT ?g WHERE {{ {sub} }} GROUP BY ?g }}"),
        ),
        (
            "?g ?h",
            format!("?s ?p ?n MINUS {{ {sub} MINUS {{ ?s ?p ?n }} }}"),
        ),
        ("?g ?h", format!("?s ?p ?n MINUS {{ GRAPH <urn:g> {sub} }}")),
        ("", format!("?s ?p ?n MINUS {{ GRAPH ?x {sub} }}")),
        (
            "",
            format!("?s ?p ?n MINUS {{ {sub} UNION {{ ?s ?p ?n }} }}"),
        ),
        (
            "",
            format!("?s ?p ?n MINUS {{ {sub} OPTIONAL {{ ?s <urn:p>+ ?n }} }}"),
        ),
        ("", format!("?s ?p ?n MINUS {{ {sub} VALUES ?n {{ 1 }} }}")),
        // An empty group has all values too, whatever is around it.
        ("", "?s ?p ?n MINUS { FILTER (1 = 1) }".to_owned()),
        ("", "?s ?p ?n MINUS { BIND (1 AS ?y) }".to_owned()),
        ("", "BIND (1 AS ?y) MINUS { ?s ?p ?n }".to_owned()),
        ("", "?s ?p ?n MINUS { GRAPH <urn:g> { } }".to_owned()),
        ("", "?s ?p ?n MINUS { MINUS { ?s ?p ?n } }".to_owned()),
        ("", format!("?s ?p ?n MINUS {{ OPTIONAL {sub} }}")),
        ("", format!("?s ?p ?n MINUS {{ {{ }} UNION {sub} }}")),
        (
            "",
            format!("?s ?p ?n MINUS {{ {{ BIND (1 AS ?y) }} {sub} }}"),
        ),
        // An empty group beside a subquery is not there.
        ("?g ?h", format!("?s ?p ?n MINUS {{ {{ }} {sub} }}")),
        (
            "?g ?h",
            format!("?s ?p ?n MINUS {{ FILTER (1 = 1) {sub} }}"),
        ),
        ("?h", format!("?s ?p ?n MINUS {{ {sub} BIND (1 AS ?g) }}")),
        (
            "?h",
            "?s ?p ?n MINUS { SELECT DISTINCT $g WHERE { ?s ?p $g } ORDER BY $g LIMIT 1 }"
                .to_owned(),
        ),
        (
            "?h",
            "?s ?p ?n MINUS { SELECT REDUCED ?n $g WHERE { ?s ?p ?n } }".to_owned(),
        ),
    ] {
        assert_eq!(unshared(&body), expected, "{body}");
    }
}
