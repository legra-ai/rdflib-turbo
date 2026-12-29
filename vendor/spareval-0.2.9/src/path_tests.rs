//! Paths of length zero: SPARQL 1.1, sections 9.1 and 18.4.

use crate::variable_scope_tests::{given, rows};
use crate::{InternalQuad, QueryEvaluator, QueryResults, QueryableDataset};
use oxrdf::{Dataset, GraphName, NamedNode, Quad, Term, Variable};
use std::cell::Cell;
use std::rc::Rc;

fn count(query: &str) -> usize {
    rows(&QueryEvaluator::new(), query).len()
}

#[test]
fn a_fixed_term_reaches_itself_without_being_in_the_graph() {
    let itself = ["o=<urn:absent>"];
    for path in [
        "<urn:p>*",
        "<urn:p>?",
        "(<urn:p>|<urn:q>)*",
        "^<urn:p>*",
        "(<urn:p>?/<urn:q>?)*",
    ] {
        for query in [
            format!("SELECT * {{ <urn:absent> {path} ?o }}"),
            format!("SELECT * {{ ?o {path} <urn:absent> }}"),
        ] {
            assert_eq!(rows(&QueryEvaluator::new(), &query), itself, "{query}");
        }
        assert_eq!(
            count(&format!("SELECT * {{ <urn:absent> {path} <urn:absent> }}")),
            1
        );
        assert_eq!(
            count(&format!("SELECT * {{ <urn:absent> {path} <urn:other> }}")),
            0
        );
    }
    assert_eq!(count("SELECT * { <urn:absent> <urn:p>+ ?o }"), 0);
    assert_eq!(count("SELECT * { 7 <urn:p>* ?o }"), 1);
    // A sequence is a join over a variable, which starts at the nodes of the graph (18.2.2.4).
    assert_eq!(count("SELECT * { <urn:absent> <urn:p>*/<urn:q>? ?o }"), 0);
    assert_eq!(
        count("SELECT * { <urn:absent> <urn:p>*/<urn:q>? <urn:absent> }"),
        1
    );
}

#[test]
fn variables_start_at_the_nodes_of_the_graph() {
    assert_eq!(count("SELECT * { ?s <urn:p>* ?o }"), 9);
    assert_eq!(
        count("SELECT * { VALUES ?s { <urn:absent> } ?s <urn:p>* ?o }"),
        0
    );
    // A given value takes the place of the variable.
    assert_eq!(
        rows(&given("s", 7), "SELECT ?s { ?s <urn:p>* ?o }"),
        ["s=7"]
    );
}

#[test]
fn a_path_between_two_fixed_terms_gives_one_row_for_each_graph() {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let data = [("a", "g"), ("b", "g"), ("a", "h")]
        .map(|(object, graph)| Quad::new(name("b"), name("p"), name(object), name(graph)))
        .into_iter()
        .collect::<Dataset>();
    assert_eq!(rows_in_graphs(&data, "<urn:b> <urn:p>+ <urn:a>"), 2);
}

fn rows_in_graphs(data: &Dataset, pattern: &str) -> usize {
    rows_in(data, &format!("GRAPH ?graph {{ {pattern} }}"))
}

fn rows_in(data: &Dataset, pattern: &str) -> usize {
    let query = spargebra::SparqlParser::new()
        .parse_query(&format!("SELECT * {{ {pattern} }}"))
        .unwrap();
    let evaluator = QueryEvaluator::new();
    let QueryResults::Solutions(rows) = evaluator.prepare(&query).execute(data).unwrap() else {
        panic!("expected SELECT solutions")
    };
    rows.count()
}

#[test]
fn a_fixed_term_reaches_itself_in_every_named_graph() {
    let name = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let data = ["g", "h"]
        .map(|graph| Quad::new(name("x"), name("p"), name(graph), name(graph)))
        .into_iter()
        .collect::<Dataset>();
    for (pattern, expected) in [
        ("<urn:absent> <urn:p>* ?o", 2),
        ("?o <urn:p>? <urn:absent>", 2),
        ("<urn:absent> <urn:p>* <urn:absent>", 2),
        ("<urn:g> <urn:p>* ?o", 2),
        ("<urn:x> <urn:p>* ?o", 4),
    ] {
        assert_eq!(rows_in_graphs(&data, pattern), expected, "{pattern}");
    }
}

#[test]
fn exists_puts_the_outer_row_into_a_path() {
    let outer = "VALUES ?x { <urn:absent> }";
    for (group, expected) in [
        ("?x <urn:p>* ?o", 1),
        ("?o <urn:p>? ?x", 1),
        ("?x <urn:p>* ?x", 1),
        ("?x <urn:p>+ ?o", 0),
        ("{ SELECT ?x { ?x <urn:p>* ?o } }", 1),
        ("FILTER EXISTS { ?x <urn:p>* ?o }", 1),
        // Only a join inside the EXISTS gives this value.
        ("VALUES ?z { <urn:absent> } ?z <urn:p>* ?o", 0),
    ] {
        for evaluator in [QueryEvaluator::new(), given("unused", 7)] {
            let query = format!("SELECT ?x {{ {outer} FILTER EXISTS {{ {group} }} }}");
            assert_eq!(rows(&evaluator, &query).len(), expected, "{query}");
        }
    }
    // The path sees ?x also in a subquery that does not return it.
    let hidden = "SELECT ?x { VALUES ?x { <urn:absent> } \
        FILTER EXISTS { { SELECT ?o { ?x <urn:p>* ?o FILTER(?o = <urn:absent>) } } } }";
    assert_eq!(count(hidden), 1);
}

#[test]
fn a_substituted_variable_reaches_itself_like_a_term() {
    let (absent, data) = (NamedNode::new_unchecked("urn:absent"), Dataset::new());
    for (pattern, expected) in [
        ("?x <urn:p>* ?o", 1),
        ("?o <urn:p>? ?x", 1),
        ("{ ?x (<urn:p>|<urn:q>)* ?x }", 1),
        ("FILTER EXISTS { ?x <urn:p>* ?o }", 1),
        ("FILTER NOT EXISTS { ?x <urn:p>* ?x }", 0),
        ("?x <urn:p>+ ?o", 0),
    ] {
        let query = spargebra::SparqlParser::new()
            .parse_query(&format!("SELECT ?x ?o {{ {pattern} }}"))
            .unwrap();
        let evaluator = QueryEvaluator::new();
        let results = evaluator
            .prepare(&query)
            .substitute_variable(Variable::new_unchecked("x"), absent.clone())
            .execute(&data)
            .unwrap();
        let QueryResults::Solutions(rows) = results else {
            panic!("expected SELECT solutions")
        };
        assert_eq!(rows.count(), expected, "{pattern}");
    }
}

/// How many ways each path has from `a` to `b`, from `b` to itself and from `b` to `a`.
/// The numbers are those of RDFLib 7.6.0, which raises an exception for a `^` inside `!`.
const WAYS: &[(&str, [usize; 3])] = &[
    ("<urn:p>", [1, 1, 0]),
    ("<urn:q>|<urn:r>", [2, 0, 0]),
    ("<urn:q>|<urn:q>", [2, 0, 0]),
    ("<urn:p>/<urn:q>", [2, 0, 0]),
    ("<urn:p>/(<urn:q>|<urn:r>)", [3, 0, 0]),
    ("(<urn:p>|<urn:q>)/(<urn:q>|<urn:r>)", [3, 0, 0]),
    ("(<urn:p>/<urn:q>)|(<urn:q>|<urn:r>)", [4, 0, 0]),
    ("(<urn:q>|<urn:r>)|<urn:p>", [3, 1, 0]),
    ("<urn:p>|^<urn:p>", [1, 2, 1]),
    ("^(<urn:q>|<urn:r>)", [0, 0, 2]),
    ("!<urn:z>", [3, 1, 0]),
    ("!<urn:q>", [2, 1, 0]),
    ("!(<urn:p>|<urn:q>)", [1, 0, 0]),
    ("!^<urn:p>", [0, 0, 2]),
    ("!(<urn:p>|^<urn:p>)", [2, 0, 2]),
    ("!(<urn:z>|^<urn:z>)", [3, 2, 3]),
    ("<urn:p>+/<urn:q>?", [3, 1, 0]),
    // These paths give each end once (18.4).
    ("(<urn:q>|<urn:r>)*", [1, 1, 0]),
    ("(<urn:q>|<urn:r>)+", [1, 0, 0]),
    ("(<urn:q>|<urn:r>)?", [1, 1, 0]),
    ("(<urn:p>/<urn:q>)+", [1, 0, 0]),
];

fn ways_data(graphs: &[&str]) -> Dataset {
    let node = |name: &str| NamedNode::new_unchecked(format!("urn:{name}"));
    let mut data = Dataset::new();
    for graph in graphs {
        for triple in [
            "a p m", "a p n", "a p b", "a q b", "a r b", "m q b", "n q b", "n r b", "b p b",
        ] {
            let [s, p, o] = [&triple[..1], &triple[2..3], &triple[4..]].map(node);
            data.insert(&if graph.is_empty() {
                Quad::new(s, p, o, GraphName::DefaultGraph)
            } else {
                Quad::new(s, p, o, node(graph))
            });
        }
    }
    data
}

#[test]
fn a_path_gives_a_row_for_each_way_with_known_and_open_ends() {
    let data = ways_data(&[""]);
    for (path, numbers) in WAYS {
        for ((start, end), number) in [("a", "b"), ("b", "b"), ("b", "a")]
            .into_iter()
            .zip(numbers)
        {
            for pattern in [
                format!("<urn:{start}> {path} <urn:{end}>"),
                format!("VALUES (?s ?e) {{ (<urn:{start}> <urn:{end}>) }} ?s {path} ?e"),
                format!("<urn:{start}> {path} ?e FILTER(?e = <urn:{end}>)"),
                format!("?s {path} <urn:{end}> FILTER(?s = <urn:{start}>)"),
                format!("?s {path} ?e FILTER(?s = <urn:{start}> && ?e = <urn:{end}>)"),
            ] {
                assert_eq!(rows_in(&data, &pattern), *number, "{pattern}");
            }
            let exists = format!("FILTER EXISTS {{ <urn:{start}> {path} <urn:{end}> }}");
            assert_eq!(rows_in(&data, &exists), usize::from(*number > 0));
        }
    }
}

#[test]
fn a_path_gives_its_rows_in_each_named_graph() {
    let data = ways_data(&["g", "h"]);
    for (path, numbers) in WAYS {
        for ((start, end), number) in [("a", "b"), ("b", "b"), ("b", "a")]
            .into_iter()
            .zip(numbers)
        {
            for pattern in [
                format!("GRAPH ?g {{ <urn:{start}> {path} <urn:{end}> }}"),
                format!("GRAPH ?g {{ <urn:{start}> {path} ?e }} FILTER(?e = <urn:{end}>)"),
                format!("GRAPH ?g {{ ?s {path} <urn:{end}> }} FILTER(?s = <urn:{start}>)"),
                format!(
                    "GRAPH ?g {{ ?s {path} ?e }} FILTER(?s = <urn:{start}> && ?e = <urn:{end}>)"
                ),
            ] {
                assert_eq!(rows_in(&data, &pattern), 2 * number, "{pattern}");
            }
            let graph = format!("GRAPH <urn:g> {{ <urn:{start}> {path} <urn:{end}> }}");
            assert_eq!(rows_in(&data, &graph), *number, "{graph}");
        }
    }
}

/// Counts the quads that the evaluator takes from the data.
struct Counted<'a> {
    data: &'a Dataset,
    taken: Rc<Cell<usize>>,
}

impl<'a> QueryableDataset<'a> for Counted<'a> {
    type InternalTerm = <&'a Dataset as QueryableDataset<'a>>::InternalTerm;
    type Error = <&'a Dataset as QueryableDataset<'a>>::Error;

    fn internal_quads_for_pattern(
        &self,
        subject: Option<&Self::InternalTerm>,
        predicate: Option<&Self::InternalTerm>,
        object: Option<&Self::InternalTerm>,
        graph_name: Option<Option<&Self::InternalTerm>>,
    ) -> impl Iterator<Item = Result<InternalQuad<Self::InternalTerm>, Self::Error>> + use<'a> {
        let taken = Rc::clone(&self.taken);
        self.data
            .internal_quads_for_pattern(subject, predicate, object, graph_name)
            .inspect(move |_| taken.set(taken.get() + 1))
    }

    fn internalize_term(&self, term: Term) -> Result<Self::InternalTerm, Self::Error> {
        self.data.internalize_term(term)
    }

    fn externalize_term(&self, term: Self::InternalTerm) -> Result<Term, Self::Error> {
        self.data.externalize_term(term)
    }
}

/// `a` reaches `b` through 1,000 nodes, by `q` and by `r`.
#[test]
fn a_question_for_one_row_stops_at_the_first_way() {
    let node = |name: String| NamedNode::new_unchecked(format!("urn:{name}"));
    let mut data = Dataset::new();
    for number in 0..1000 {
        let middle = format!("m{number}");
        for (s, p, o) in [
            ("a", "p", &*middle),
            (&middle, "q", "b"),
            (&middle, "r", "b"),
        ] {
            let [s, p, o] = [s, p, o].map(|name| node(name.to_owned()));
            data.insert(&Quad::new(s, p, o, GraphName::DefaultGraph));
        }
    }
    for path in [
        "(<urn:p>/<urn:q>)|(<urn:p>/<urn:r>)",
        "(<urn:p>/(<urn:q>|<urn:r>))|<urn:z>",
        "(<urn:p>/!<urn:z>)|<urn:z>",
        "(<urn:p>/(<urn:q>|<urn:r>))+",
        "(<urn:p>/(<urn:q>|<urn:r>))*",
        "(<urn:p>/(<urn:q>|<urn:r>))?",
    ] {
        let path = format!("<urn:a> {path} <urn:b>");
        for query in [
            format!("ASK {{ {path} }}"),
            format!("SELECT * {{ {path} }} LIMIT 1"),
            format!("SELECT * {{ FILTER EXISTS {{ {path} }} }}"),
            format!("SELECT * {{ FILTER NOT EXISTS {{ {path} }} }}"),
        ] {
            for evaluator in [QueryEvaluator::new(), given("unused", 7)] {
                let taken = Rc::new(Cell::new(0));
                let counted = Counted {
                    data: &data,
                    taken: Rc::clone(&taken),
                };
                let parsed = spargebra::SparqlParser::new().parse_query(&query).unwrap();
                match evaluator.prepare(&parsed).execute(counted).unwrap() {
                    QueryResults::Boolean(found) => assert!(found, "{query}"),
                    QueryResults::Solutions(rows) => {
                        let expected = usize::from(!query.contains("NOT"));
                        assert_eq!(rows.map(Result::unwrap).count(), expected, "{query}");
                    }
                    QueryResults::Graph(_) => panic!("expected no graph"),
                }
                assert!(taken.get() < 10, "{query} took {} quads", taken.get());
            }
        }
    }
}
