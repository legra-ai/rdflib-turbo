//! `GRAPH ?g` evaluates its group once for each named graph (SPARQL 1.1, 18.6).
use crate::{
    InternalQuad, QueryEvaluator, QueryResults, QuerySolutionIter, QueryableDataset, ServiceHandler,
};
use oxiri::Iri;
use oxrdf::{NamedNode, Term, Variable};
use spargebra::algebra::GraphPattern;
use spargebra::{Query, SparqlParser};
use std::cell::Cell;
use std::convert::Infallible;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// The graphs g1 { a p b }, g2 { a p b . c p g2 } and g3 { }, and the default graph { d p d }.
#[derive(Default)]
struct Graphs {
    scans: Rc<Cell<usize>>,
}

fn node(name: &str) -> Term {
    NamedNode::new_unchecked(format!("http://e/{name}")).into()
}

impl<'a> QueryableDataset<'a> for Graphs {
    type InternalTerm = Term;
    type Error = Infallible;

    fn internal_quads_for_pattern(
        &self,
        subject: Option<&Term>,
        predicate: Option<&Term>,
        object: Option<&Term>,
        graph: Option<Option<&Term>>,
    ) -> impl Iterator<Item = Result<InternalQuad<Term>, Infallible>> + use<'a> {
        self.scans.set(self.scans.get() + 1);
        let (subject, predicate, object) = (subject.cloned(), predicate.cloned(), object.cloned());
        let graph = graph.map(|graph| graph.cloned());
        [
            ("a", "b", Some("g1")),
            ("a", "b", Some("g2")),
            ("c", "g2", Some("g2")),
            ("d", "d", None),
        ]
        .map(|(subject, object, graph)| InternalQuad {
            subject: node(subject),
            predicate: node("p"),
            object: node(object),
            graph_name: graph.map(node),
        })
        .into_iter()
        .filter(move |quad| {
            subject.as_ref().is_none_or(|term| *term == quad.subject)
                && predicate
                    .as_ref()
                    .is_none_or(|term| *term == quad.predicate)
                && object.as_ref().is_none_or(|term| *term == quad.object)
                && graph
                    .as_ref()
                    .map_or(quad.graph_name.is_some(), |name| *name == quad.graph_name)
        })
        .map(Ok)
    }

    fn internal_named_graphs(&self) -> impl Iterator<Item = Result<Term, Infallible>> + use<'a> {
        ["g1", "g2", "g3"].map(node).into_iter().map(Ok)
    }

    fn contains_internal_graph_name(&self, name: &Term) -> Result<bool, Infallible> {
        Ok(["g1", "g2", "g3"].map(node).contains(name))
    }

    fn internalize_term(&self, term: Term) -> Result<Term, Infallible> {
        Ok(term)
    }

    fn externalize_term(&self, term: Term) -> Result<Term, Infallible> {
        Ok(term)
    }
}

fn rows(evaluator: &QueryEvaluator, query: &str) -> Vec<String> {
    let query = SparqlParser::new()
        .with_prefix("", "http://e/")
        .unwrap()
        .parse_query(query)
        .unwrap();
    let results = evaluator.prepare(&query).execute(Graphs::default());
    let QueryResults::Solutions(solutions) = results.unwrap() else {
        panic!("a SELECT query")
    };
    let mut rows = solutions
        .map(|row| {
            let row = row.unwrap();
            let mut row = row
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        Term::NamedNode(node) => node.as_str().trim_start_matches("http://e/"),
                        Term::Literal(literal) => literal.value(),
                        other => panic!("unexpected {other}"),
                    };
                    format!("{}={value}", name.as_str())
                })
                .collect::<Vec<_>>();
            row.sort();
            row.join(" ")
        })
        .collect::<Vec<_>>();
    rows.sort();
    rows
}

#[test]
fn every_group_is_evaluated_for_each_named_graph() {
    let cases: &[(&str, &[&str])] = &[
        // The name is not bound in the group.
        ("SELECT * { GRAPH ?g { FILTER(BOUND(?g)) } }", &[]),
        ("SELECT * { GRAPH ?g { ?s :p ?o FILTER(?g = :g1) } }", &[]),
        (
            "SELECT * { GRAPH ?g { ?s :p ?o } FILTER(?g = :g1) }",
            &["g=g1 o=b s=a"],
        ),
        (
            "SELECT * { GRAPH ?g { :a :p ?o BIND(?g AS ?n) } }",
            &["g=g1 o=b", "g=g2 o=b"],
        ),
        // The name joins the rows of the group.
        ("SELECT * { GRAPH ?g { ?s :p ?g } }", &["g=g2 s=c"]),
        (
            "SELECT * { GRAPH ?g { ?s :p :b OPTIONAL { ?x :p ?g } } }",
            // In g1 the optional part gives ?g another value, so the row goes.
            &["g=g2 s=a x=c"],
        ),
        // MINUS doesn't find the name as a shared variable.
        (
            "SELECT * { GRAPH ?g { ?s :p :b MINUS { ?x :p :b } } }",
            &["g=g1 s=a", "g=g2 s=a"],
        ),
        // Subqueries work on one graph, and keep the name.
        (
            "SELECT * { GRAPH ?g { SELECT (COUNT(*) AS ?c) { ?s :p ?o } } }",
            &["c=0 g=g3", "c=1 g=g1", "c=2 g=g2"],
        ),
        (
            "SELECT * { GRAPH ?g { SELECT ?s { ?s :p ?o } ORDER BY ?s LIMIT 1 } }",
            &["g=g1 s=a", "g=g2 s=a"],
        ),
        (
            "SELECT * { GRAPH ?g { SELECT DISTINCT ?p { ?s ?p ?o } } }",
            &["g=g1 p=p", "g=g2 p=p"],
        ),
        // Groups without a triple pattern.
        (
            "SELECT * { GRAPH ?g { VALUES (?g ?x) { (UNDEF 1) (:g1 2) (:none 3) } } }",
            &["g=g1 x=1", "g=g1 x=2", "g=g2 x=1", "g=g3 x=1"],
        ),
        (
            "SELECT * { GRAPH ?g { GRAPH ?h { :c :p ?o } } }",
            &["g=g1 h=g2 o=g2", "g=g2 h=g2 o=g2", "g=g3 h=g2 o=g2"],
        ),
        (
            "SELECT * { GRAPH ?g { GRAPH ?g { :c :p ?o } } }",
            &["g=g2 o=g2"],
        ),
        // Only graphs of the dataset have rows.
        ("SELECT * { GRAPH :none { VALUES ?x { 1 } } }", &[]),
        ("SELECT * { GRAPH :g3 { VALUES ?x { 1 } } }", &["x=1"]),
        (
            "SELECT * { VALUES ?g { :g1 :none } GRAPH ?g { VALUES ?x { 1 } } }",
            &["g=g1 x=1"],
        ),
        // The check that a graph exists sees the name through a subquery without it.
        (
            "SELECT * { VALUES ?g { :g1 :none } GRAPH ?g { GRAPH :g2 { SELECT (COUNT(*) AS ?c) { ?s :p ?o } } } }",
            &["c=2 g=g1"],
        ),
        // A filter in an optional group doesn't see a value from outside that group.
        (
            "SELECT * { GRAPH ?h { OPTIONAL { GRAPH ?g { ?z :p :b FILTER(?x = ?x) } } :c :p ?x } }",
            &["h=g2 x=g2"],
        ),
        // What another graph has doesn't count, also where RDFLib's order forgets a part of the row.
        (
            "SELECT * { GRAPH ?g { ?s :p ?o OPTIONAL { :c :p ?x } } }",
            &["g=g1 o=b s=a", "g=g2 o=b s=a x=g2", "g=g2 o=g2 s=c x=g2"],
        ),
        (
            "SELECT * { GRAPH ?g { ?s :p ?o OPTIONAL { SELECT ?s { ?s :p ?x . :c :p ?y } } } }",
            &["g=g1 o=b s=a", "g=g2 o=b s=a", "g=g2 o=g2 s=c"],
        ),
        (
            "SELECT * { VALUES ?g { :g1 } GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { :c :p ?x } } }",
            &["g=g1 o=b s=a"],
        ),
        (
            "SELECT * { GRAPH ?g { :a :p ?o } GRAPH ?g { ?s :p ?o FILTER NOT EXISTS { :c :p ?x } } }",
            &["g=g1 o=b s=a"],
        ),
        // Naming a graph twice is naming it once.
        (
            "SELECT * FROM NAMED :g1 FROM NAMED :g1 { GRAPH ?g { ?s :p ?o } }",
            &["g=g1 o=b s=a"],
        ),
        // Two groups with the same name, and a name from outside.
        (
            "SELECT * { GRAPH ?g { :c :p ?o } GRAPH ?g { ?s :p :b MINUS { ?x :p :none } } }",
            &["g=g2 o=g2 s=a"],
        ),
        (
            "SELECT * { :d :p ?s FILTER EXISTS { GRAPH ?g { :a :p :b MINUS { ?x :p :g2 } } } }",
            &["s=d"],
        ),
    ];
    for (query, expected) in cases {
        for evaluator in [
            QueryEvaluator::new(),
            QueryEvaluator::new().without_optimizations(),
            QueryEvaluator::new().with_initial_bindings([]),
        ] {
            assert_eq!(rows(&evaluator, query), *expected, "{query}");
        }
    }
}

#[test]
fn a_subquery_in_exists_uses_the_values_and_the_graph_of_its_row() {
    let all = ["g=g1 o=b s=a", "g=g2 o=b s=a", "g=g2 o=g2 s=c"];
    let (g1, g2, last) = (&all[..1], &all[1..], &all[2..]);
    // LIMIT and COUNT make the group one that is evaluated for each graph.
    let cases: &[(&str, &str, &[&str])] = &[
        // In the group. The subquery doesn't return ?o or ?s, and reads the graph of its row.
        ("in", "SELECT ?s { ?x :p ?s . ?s :p ?o }", &[]),
        ("in", "SELECT ?s { ?x :p ?o FILTER(?x = :c) }", last),
        ("in", "SELECT ?s { ?x :p ?o FILTER(?x = :c) } LIMIT 1", last),
        ("in", "SELECT ?s { :c :p ?x }", g2),
        ("in", "SELECT ?s { :c :p ?x } LIMIT 1", g2),
        // In the group ?g has no value, so this finds g2 for every row of g2.
        ("in", "SELECT ?s { :c :p ?g } LIMIT 1", g2),
        // After the group ?g has a value, also if the subquery doesn't return it.
        ("after", "SELECT ?s { GRAPH ?g { :c :p ?x } }", g2),
        (
            "after",
            "SELECT ?s { GRAPH ?g { SELECT ?x { :c :p ?x } LIMIT 1 } }",
            g2,
        ),
        (
            "after",
            "SELECT ?s { GRAPH ?g { ?x :p ?o FILTER(?x = :c) } }",
            last,
        ),
        (
            "after",
            "SELECT ?s { GRAPH ?g { SELECT ?s { ?x :p ?o FILTER(?x = :c) } LIMIT 1 } }",
            last,
        ),
        (
            "after",
            "GRAPH ?g { SELECT ?s { ?x :p ?o FILTER(?x = :c) } LIMIT 1 }",
            last,
        ),
        (
            "after",
            "SELECT ?s { GRAPH ?g { SELECT (COUNT(*) AS ?n) { ?x :p ?y } } FILTER(?n = 1) }",
            g1,
        ),
        // The hidden name is not a variable that both sides of MINUS share.
        (
            "after",
            "SELECT ?k { GRAPH ?g { :a :p ?y MINUS { ?z :p :g2 } } }",
            &all,
        ),
        // Another name is another graph.
        (
            "after",
            "SELECT ?s { GRAPH ?h { SELECT ?x { :c :p ?x } LIMIT 1 } }",
            &all,
        ),
    ];
    for (place, exists, expected) in cases {
        let others = (all.iter().copied())
            .filter(|row| !expected.contains(row))
            .collect::<Vec<_>>();
        for (not, expected) in [("", *expected), ("NOT ", others.as_slice())] {
            let filter = format!("FILTER {not}EXISTS {{ {exists} }}");
            let query = match *place {
                "in" => format!("SELECT * {{ GRAPH ?g {{ ?s :p ?o {filter} }} }}"),
                _ => format!("SELECT * {{ GRAPH ?g {{ ?s :p ?o }} {filter} }}"),
            };
            for evaluator in [
                QueryEvaluator::new(),
                QueryEvaluator::new().without_optimizations(),
                QueryEvaluator::new().with_initial_bindings([]),
            ] {
                assert_eq!(rows(&evaluator, &query), expected, "{query}");
            }
        }
    }
}

#[test]
fn a_bound_name_and_a_limit_leave_the_other_graphs_unread() {
    let count = |query: &str, rows: usize| {
        let query = SparqlParser::new()
            .with_prefix("", "http://e/")
            .unwrap()
            .parse_query(query)
            .unwrap();
        let graphs = Graphs::default();
        let scans = Rc::clone(&graphs.scans);
        let evaluator = QueryEvaluator::new();
        let QueryResults::Solutions(solutions) = evaluator.prepare(&query).execute(graphs).unwrap()
        else {
            panic!("a SELECT query")
        };
        assert_eq!(solutions.count(), rows);
        scans.get()
    };
    let group = "GRAPH ?g { ?s :p ?o MINUS { ?x :p :none } }";
    // Two scans for each graph: the right side of MINUS, and its left side.
    assert_eq!(count(&format!("SELECT * {{ {group} }}"), 3), 6);
    assert_eq!(count(&format!("SELECT * {{ {group} }} LIMIT 1"), 1), 2);
    assert_eq!(
        count(&format!("SELECT * {{ {group} FILTER(?g = :g2) }}"), 2),
        2
    );
}

#[test]
fn the_check_for_a_graph_does_not_bring_back_a_given_value() {
    let given = |name| {
        QueryEvaluator::new().with_initial_bindings([(Variable::new_unchecked(name), node("a"))])
    };
    // A subquery leaves out what it does not select, as in RDFLib.
    let count = "GRAPH :g1 { SELECT (COUNT(*) AS ?c) { } }";
    assert_eq!(
        rows(&given("y"), &format!("SELECT ?c ?y {{ {count} }}")),
        ["c=1"]
    );
    assert_eq!(
        rows(
            &given("y"),
            &format!("SELECT ?c {{ {count} MINUS {{ :a :p ?z . ?y :p ?z }} }}")
        ),
        ["c=1"]
    );
    assert_eq!(
        rows(
            &given("y"),
            "SELECT ?c { GRAPH :none { SELECT (COUNT(*) AS ?c) { } } }"
        ),
        [""; 0]
    );
    // Neither does a filter that selects the graph.
    assert_eq!(
        rows(
            &given("y"),
            &format!(
                "SELECT ?y ?g {{ GRAPH ?g {{ SELECT (COUNT(*) AS ?c) {{ }} }} FILTER(?g = :g1) }}"
            )
        ),
        ["g=g1"]
    );
    // A filter outside does not replace a given graph name.
    assert_eq!(
        rows(&given("g"), "SELECT ?g { GRAPH ?g { } FILTER(?g = :g1) }"),
        [""; 0]
    );
    // A group that is empty in the query keeps it.
    assert_eq!(rows(&given("y"), "SELECT ?y { GRAPH :g1 { } }"), ["y=a"]);
}

#[test]
fn minus_shares_neither_the_graph_name_nor_what_its_caller_excludes() {
    let text = "SELECT ?g ?s ?y { GRAPH ?g { ?s <http://e/p> ?y MINUS { ?t <http://e/p> ?y } } }";
    let run = |exclude: bool| {
        let mut query = SparqlParser::new().parse_query(text).unwrap();
        let Query::Select { pattern, .. } = &mut query else {
            unreachable!()
        };
        let GraphPattern::Project { inner, .. } = pattern else {
            panic!("{pattern:?}")
        };
        let GraphPattern::Graph { inner, .. } = inner.as_mut() else {
            panic!("{inner:?}")
        };
        let GraphPattern::Minus { unshared, .. } = inner.as_mut() else {
            panic!("{inner:?}")
        };
        if exclude {
            unshared.push(Variable::new_unchecked("y"));
        }
        let results = QueryEvaluator::new()
            .prepare(&query)
            .substitute_variable(Variable::new_unchecked("y"), node("b"))
            .execute(Graphs::default())
            .unwrap();
        let QueryResults::Solutions(solutions) = results else {
            unreachable!()
        };
        solutions.map(Result::unwrap).count()
    };
    assert_eq!(run(false), 0);
    // Without ?y the sides share nothing, so both rows stay.
    assert_eq!(run(true), 2);
}

/// Keeps the pattern that it was asked, and answers one empty solution.
struct Endpoint(Arc<Mutex<Vec<String>>>);

impl ServiceHandler for Endpoint {
    type Error = Infallible;

    fn handle(
        &self,
        pattern: &GraphPattern,
        _base_iri: Option<&Iri<String>>,
    ) -> Result<QuerySolutionIter<'static>, Infallible> {
        self.0.lock().unwrap().push(pattern.to_string());
        Ok(QuerySolutionIter::new(
            [].into(),
            std::iter::once(Ok((Arc::from([]), Vec::new()).into())),
        ))
    }
}

#[test]
fn a_service_gets_its_own_groups_and_not_the_graph_in_use() {
    for (group, sent) in [
        ("?s :p ?o", "?s <http://e/p> ?o ."),
        (
            "GRAPH ?h { ?s :p ?o MINUS { ?x :p ?y } }",
            "GRAPH ?h { ?s <http://e/p> ?o . MINUS { ?x <http://e/p> ?y . } }",
        ),
    ] {
        let asked = Arc::default();
        let evaluator = QueryEvaluator::new().with_service_handler(
            NamedNode::new_unchecked("http://e/endpoint"),
            Endpoint(Arc::clone(&asked)),
        );
        let query = format!("SELECT ?g {{ GRAPH ?g {{ SERVICE :endpoint {{ {group} }} }} }}");
        assert_eq!(
            rows(&evaluator, &query),
            ["g=g1", "g=g2", "g=g3"],
            "{query}"
        );
        let asked = asked.lock().unwrap();
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|pattern| pattern == sent), "{asked:?}");
    }
}
