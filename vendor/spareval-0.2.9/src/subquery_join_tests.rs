//! A subquery beside other patterns: the same rows as evaluated on its own, for less work.
//! SPARQL 1.1, sections 12 and 18.2.1.

use crate::{InternalQuad, QueryEvaluator, QueryResults, QueryableDataset};
use oxrdf::vocab::xsd;
use oxrdf::{Dataset, GraphName, Literal, NamedNode, Quad, Term, Variable};
use std::cell::Cell;
use std::rc::Rc;

/// Counts the quads that a query reads.
#[derive(Clone)]
pub(crate) struct Counted<'a> {
    pub(crate) data: &'a Dataset,
    pub(crate) taken: Rc<Cell<usize>>,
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

fn name(name: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("urn:{name}"))
}

fn quad(subject: &str, predicate: &str, object: impl Into<Term>) -> Quad {
    let (subject, predicate) = (name(subject), name(predicate));
    Quad::new(subject, predicate, object, GraphName::DefaultGraph)
}

/// The sorted rows, and the number of quads that were read for them.
fn answer(
    evaluator: &QueryEvaluator,
    data: &Dataset,
    query: &str,
    given: Option<(&str, Term)>,
) -> (Vec<String>, usize) {
    let parsed = spargebra::SparqlParser::new()
        .parse_query(query)
        .unwrap_or_else(|error| panic!("{error}: {query}"));
    let taken = Rc::new(Cell::new(0));
    let counted = Counted {
        data,
        taken: Rc::clone(&taken),
    };
    let mut prepared = evaluator.prepare(&parsed);
    if let Some((variable, value)) = given {
        prepared = prepared.substitute_variable(Variable::new_unchecked(variable), value);
    }
    let QueryResults::Solutions(rows) = prepared.execute(counted).unwrap() else {
        panic!("expected SELECT solutions")
    };
    let mut rows = rows
        .map(|row| {
            let row = row.unwrap();
            let mut row = row
                .iter()
                .map(|(name, term)| format!("{name}={term}"))
                .collect::<Vec<_>>();
            row.sort_unstable();
            row.join(" ")
        })
        .collect::<Vec<_>>();
    rows.sort_unstable();
    (rows, taken.get())
}

/// The rows with and without the optimizer, which has to give the same ones.
fn same_rows(data: &Dataset, query: &str) -> Vec<String> {
    let (rows, _) = answer(&QueryEvaluator::new(), data, query, None);
    let alone = QueryEvaluator::new().without_optimizations();
    assert_eq!(rows, answer(&alone, data, query, None).0, "{query}");
    rows
}

/// 2,000 subjects with two values each, of which 20 have the kind `rare`.
fn many() -> Dataset {
    (0..2000)
        .flat_map(|number| {
            let subject = format!("s{number}");
            let kind = if number % 100 == 0 { "rare" } else { "usual" };
            [
                quad(&subject, "kind", name(kind)),
                quad(&subject, "value", Literal::from(number)),
                quad(&subject, "value", Literal::from(-number - 1)),
            ]
        })
        .collect()
}

const COUNT: &str = "SELECT ?s (COUNT(?x) AS ?n) { ?s <urn:value> ?x } GROUP BY ?s";

#[cfg(feature = "sep-0006")]
#[test]
fn a_subquery_beside_few_rows_reads_only_their_quads() {
    let data = many();
    for subquery in [
        COUNT,
        "SELECT ?s ?x { ?s <urn:value> ?x }",
        "SELECT DISTINCT ?s ?x { ?s <urn:value> ?x }",
        "SELECT REDUCED ?s ?x { ?s <urn:value> ?x }",
        "SELECT ?s ?x { ?s <urn:value> ?x } ORDER BY ?x",
        "SELECT ?s (MAX(?x) AS ?n) { ?s <urn:value> ?x FILTER(?x != 5) } GROUP BY ?s",
        "SELECT ?s (SUM(?x) AS ?n) { ?s <urn:value> ?x } GROUP BY ?s HAVING(COUNT(*) > 1)",
        "SELECT ?s ?n { { SELECT ?s (COUNT(?x) AS ?n) { ?s <urn:value> ?x } GROUP BY ?s } }",
    ] {
        for query in [
            format!("SELECT * {{ ?s <urn:kind> <urn:rare> {{ {subquery} }} }}"),
            format!("SELECT * {{ {{ {subquery} }} ?s <urn:kind> <urn:rare> }}"),
            format!("SELECT * {{ ?s <urn:kind> <urn:rare> OPTIONAL {{ {subquery} }} }}"),
        ] {
            assert!(same_rows(&data, &query).len() >= 20, "{query}");
            let (_, taken) = answer(&QueryEvaluator::new(), &data, &query, None);
            assert!(taken <= 100, "{taken} quads read: {query}");
        }
    }
}

#[cfg(feature = "sep-0006")]
#[test]
fn a_group_beside_few_rows_reads_only_their_quads() {
    let mut data = many();
    let quads = data.iter().map(|quad| {
        let (subject, predicate, object) = (quad.subject, quad.predicate, quad.object);
        Quad::new(subject, predicate, object, name("g"))
    });
    data.extend(quads.collect::<Vec<_>>());
    let few = "?s <urn:kind> <urn:rare>";
    let least = "SELECT ?s (MIN(?x) AS ?m) { ?s <urn:value> ?x } GROUP BY ?s";
    for pattern in [
        format!("{few} {{ {{ {COUNT} }} UNION {{ {least} }} }}"),
        format!("{few} {{ {COUNT} }} {{ {least} }}"),
        format!("GRAPH <urn:g> {{ {few} {{ {COUNT} }} }}"),
        format!("GRAPH ?g {{ {few} {{ {COUNT} }} }}"),
        format!("GRAPH <urn:g> {{ {few} OPTIONAL {{ {COUNT} }} }}"),
        format!("GRAPH ?g {{ {few} OPTIONAL {{ {COUNT} }} }}"),
        format!("VALUES ?s {{ <urn:s5> <urn:s6> }} {{ {COUNT} }}"),
        format!("BIND(<urn:s5> AS ?s) {{ {COUNT} }}"),
        format!("{few} {{ ?s <urn:value> ?x OPTIONAL {{ ?s <urn:kind> ?k }} }}"),
        format!("{few} {{ ?s <urn:value> ?x MINUS {{ ?s <urn:kind> ?k ; <urn:value> 0 }} }}"),
        format!("{few} OPTIONAL {{ ?s <urn:value> ?x OPTIONAL {{ ?s <urn:kind> ?k }} }}"),
    ] {
        let query = format!("SELECT * {{ {pattern} }}");
        assert!(!same_rows(&data, &query).is_empty(), "{query}");
        let (_, taken) = answer(&QueryEvaluator::new(), &data, &query, None);
        assert!(taken <= 200, "{taken} quads read: {query}");
    }
}

#[test]
fn a_subquery_beside_all_rows_is_evaluated_once() {
    let data = many();
    for (query, expected) in [
        (
            format!("SELECT * {{ ?s <urn:kind> ?kind {{ {COUNT} }} }}"),
            2000,
        ),
        (
            "SELECT * { ?s <urn:kind> ?kind { SELECT ?s { ?s <urn:value> ?x } LIMIT 10 } }"
                .to_owned(),
            10,
        ),
    ] {
        assert_eq!(same_rows(&data, &query).len(), expected, "{query}");
        let (_, taken) = answer(&QueryEvaluator::new(), &data, &query, None);
        assert!(taken <= 6000, "{taken} quads read: {query}");
    }
}

/// `many`, where all subjects also have a class, a next one and one of 20 colours.
#[cfg(feature = "sep-0006")]
fn many_with_a_class() -> Dataset {
    let mut data = many();
    data.extend((0..2000).flat_map(|number| {
        let subject = format!("s{number}");
        let class = Quad::new(
            name(&subject),
            oxrdf::vocab::rdf::TYPE.into_owned(),
            name("All"),
            GraphName::DefaultGraph,
        );
        [
            class,
            quad(&subject, "next", name(&format!("s{}", (number + 1) % 2000))),
            quad(&subject, "colour", name(&format!("c{}", number * 7 % 20))),
        ]
    }));
    data
}

#[cfg(feature = "sep-0006")]
fn taken(data: &Dataset, query: &str) -> usize {
    let parsed = spargebra::SparqlParser::new().parse_query(query).unwrap();
    let taken = Rc::new(Cell::new(0));
    let counted = Counted {
        data,
        taken: Rc::clone(&taken),
    };
    match QueryEvaluator::new()
        .prepare(&parsed)
        .execute(counted)
        .unwrap()
    {
        QueryResults::Solutions(rows) => assert!(rows.map(Result::unwrap).count() > 0, "{query}"),
        QueryResults::Boolean(found) => assert!(found, "{query}"),
        QueryResults::Graph(_) => unreachable!(),
    }
    taken.get()
}

/// The forms of a review with 100,000 subjects, where one complete evaluation took 60 to 100 ms.
#[cfg(feature = "sep-0006")]
#[test]
fn a_complete_evaluation_is_not_chosen_for_few_rows() {
    let data = many_with_a_class();
    let class = "SELECT ?s (COUNT(?x) AS ?k) { ?s a <urn:All> ; <urn:value> ?x } GROUP BY ?s";
    let plain = "SELECT ?s ?x { ?s a <urn:All> ; <urn:value> ?x }";
    let optional =
        "SELECT ?s (COUNT(?z) AS ?k) { ?s a <urn:All> OPTIONAL { ?s <urn:value> ?z } } GROUP BY ?s";
    let latest = "SELECT ?s (MAX(?v) AS ?x) { ?s <urn:value> ?v } GROUP BY ?s";
    let few = "?s <urn:kind> <urn:rare> .";
    let mut too_many = Vec::new();
    let mut patterns = vec![
        format!("{few} ?s <urn:value> ?x {{ {latest} }}"),
        format!("{{ {latest} }} ?s <urn:value> ?x . {few}"),
        format!("{few} ?s <urn:value> ?x OPTIONAL {{ {latest} }}"),
        format!("{few} ?s <urn:value> ?x {{ {} }}", latest.replace("SELECT", "SELECT DISTINCT")),
        format!("{{ SELECT ?s {{ ?s a <urn:All> }} LIMIT 20 }} OPTIONAL {{ {class} }}"),
        format!("BIND(IRI(CONCAT(\"urn:s\", \"5\")) AS ?s) {{ {COUNT} }}"),
        format!("BIND(IRI(CONCAT(\"urn:s\", \"5\")) AS ?s) OPTIONAL {{ {COUNT} }}"),
        format!("?o <urn:kind> <urn:rare> BIND(IRI(CONCAT(\"urn:s\", \"5\")) AS ?s) {{ {COUNT} }}"),
        format!("?o <urn:kind> <urn:rare> BIND(IRI(STR(?o)) AS ?s) {{ {COUNT} }} {{ {latest} }}"),
        "BIND(IRI(CONCAT(\"urn:s\", \"5\")) AS ?s) { ?s <urn:value> ?x OPTIONAL { ?s <urn:kind> ?k } }"
            .to_owned(),
        format!("{few} MINUS {{ ?s <urn:absent> ?o }} {{ {COUNT} }}"),
        format!("{few} MINUS {{ ?s <urn:absent> ?o }} OPTIONAL {{ {COUNT} }}"),
        // In the loop, the class of ?o is no place to start.
        format!("{few} {{ SELECT ?s (COUNT(?o) AS ?k) {{ ?o a <urn:All> . ?s <urn:next> ?o }} GROUP BY ?s }}"),
    ];
    for subquery in [class, plain, optional] {
        patterns.extend([
            format!("{few} {{ {subquery} }}"),
            format!("{few} OPTIONAL {{ {subquery} }}"),
            format!("VALUES ?s {{ <urn:s5> }} {{ {subquery} }}"),
            format!("VALUES ?s {{ <urn:s5> }} OPTIONAL {{ {subquery} }}"),
        ]);
    }
    for pattern in patterns {
        let query = format!("SELECT * {{ {pattern} }}");
        assert!(!same_rows(&data, &query).is_empty(), "{query}");
        let taken = taken(&data, &query);
        if taken > 250 {
            too_many.push(format!("{taken} quads read: {query}"));
        }
    }
    for query in [
        format!("ASK {{ ?s <urn:next> ?o {{ {COUNT} }} }}"),
        format!("SELECT * {{ ?s <urn:next> ?o {{ {COUNT} }} }} LIMIT 5"),
        format!("SELECT * {{ ?s <urn:next> ?o OPTIONAL {{ {COUNT} }} }} LIMIT 5"),
        format!("SELECT * {{ ?s a <urn:All> OPTIONAL {{ {class} }} }} LIMIT 5"),
    ] {
        let taken = taken(&data, &query);
        if taken > 50 {
            too_many.push(format!("{taken} quads read: {query}"));
        }
    }
    assert!(too_many.is_empty(), "{too_many:#?}");
}

/// The colours outside repeat: 100 times each.
#[cfg(feature = "sep-0006")]
#[test]
fn a_key_that_repeats_is_read_once() {
    let mut data = many_with_a_class();
    data.extend((0..20).map(|number| {
        let colour = format!("c{number}");
        quad(&colour, "name", Literal::from(number))
    }));
    let count = "SELECT ?c (COUNT(?t) AS ?k) { ?t <urn:colour> ?c } GROUP BY ?c";
    let distinct = "SELECT DISTINCT ?c ?kind { ?t <urn:colour> ?c ; <urn:kind> ?kind }";
    let named = "SELECT ?c (COUNT(?t) AS ?k) { ?t <urn:colour> ?c ; <urn:value> ?x . ?c <urn:name> ?n } GROUP BY ?c";
    for outside in [
        "?s <urn:colour> ?c",
        "?s a <urn:All> ; <urn:colour> ?c",
        "?s <urn:kind> <urn:usual> ; <urn:colour> ?c",
    ] {
        for subquery in [count, distinct, named] {
            for query in [
                format!("SELECT * {{ {outside} {{ {subquery} }} }}"),
                format!("SELECT * {{ {outside} OPTIONAL {{ {subquery} }} }}"),
            ] {
                assert!(same_rows(&data, &query).len() >= 1980, "{query}");
                let taken = taken(&data, &query);
                assert!(taken <= 15_000, "{taken} quads read: {query}");
            }
        }
    }
}

/// `a` has `p` 1 and 01, which are equal but not the same term, and `b` has no `q`.
fn few() -> Dataset {
    let number = |text: &str| Literal::new_typed_literal(text, xsd::INTEGER);
    [
        quad("a", "k", name("k")),
        quad("b", "k", name("k")),
        quad("a", "p", number("1")),
        quad("a", "p", number("01")),
        quad("b", "p", number("1")),
        quad("a", "q", number("1")),
        quad("a", "q", number("01")),
        quad("a", "q", number("2")),
    ]
    .into_iter()
    .collect()
}

#[test]
fn the_outer_row_never_changes_the_rows_of_a_subquery() {
    let data = few();
    for (query, expected) in [
        // ?x is another variable in the subquery.
        (
            "?s <urn:k> <urn:k> ; <urn:q> ?x { SELECT ?s (COUNT(?x) AS ?n) { ?s <urn:p> ?x } GROUP BY ?s }",
            3,
        ),
        ("?s <urn:p> ?x { SELECT ?s { ?s <urn:q> ?x } }", 6),
        // Without a key there is one group for no rows too.
        (
            "?s <urn:k> <urn:k> { SELECT (COUNT(?s) AS ?n) { ?s <urn:q> 2 } }",
            2,
        ),
        // A group without a value for ?x fits every ?x, beside the group with that value.
        (
            "?t <urn:q> ?x { SELECT ?x (COUNT(*) AS ?n) { ?s <urn:k> <urn:k> OPTIONAL { ?s <urn:q> ?x } } GROUP BY ?x }",
            6,
        ),
        (
            "?t <urn:q> ?x { SELECT DISTINCT ?x { ?s <urn:k> <urn:k> OPTIONAL { ?s <urn:q> ?x } } }",
            6,
        ),
        (
            "<urn:a> <urn:q> ?x { SELECT DISTINCT ?x { { ?s <urn:p> ?x } UNION { ?s <urn:k> ?y } } }",
            5,
        ),
        (
            "<urn:a> <urn:q> ?x { SELECT ?x (COUNT(*) AS ?n) { { ?s <urn:p> ?x } UNION { ?s <urn:k> ?y } } GROUP BY ?x }",
            5,
        ),
        (
            "?s <urn:k> <urn:k> ; <urn:q> ?x { SELECT DISTINCT ?s ?x { { ?s <urn:p> ?x } UNION { ?s <urn:k> ?y } } }",
            5,
        ),
        (
            "?s <urn:k> <urn:k> ; <urn:q> ?x { SELECT ?s ?x (COUNT(*) AS ?n) { { ?s <urn:p> ?x } UNION { ?s <urn:k> ?y } } GROUP BY ?s ?x }",
            5,
        ),
        // Equal values are different keys and different rows.
        (
            "<urn:b> <urn:p> ?x { SELECT ?x (COUNT(*) AS ?n) { ?s <urn:q> ?x } GROUP BY ?x }",
            1,
        ),
        (
            "<urn:b> <urn:p> ?x { SELECT DISTINCT ?x { ?s <urn:q> ?x } }",
            1,
        ),
        // MINUS compares ?x only with a value that the group has itself.
        (
            "<urn:a> <urn:q> ?x { ?s <urn:k> <urn:k> MINUS { ?s <urn:p> ?x } }",
            0,
        ),
        (
            "<urn:a> <urn:q> ?x { ?s <urn:k> <urn:k> MINUS { ?t <urn:p> 1 } }",
            6,
        ),
        (
            "<urn:a> <urn:q> ?x { ?s <urn:k> <urn:k> OPTIONAL { ?s <urn:q> ?x } MINUS { ?s <urn:p> ?x } }",
            1,
        ),
        // OPTIONAL gives the group a value that the outer row does not have.
        (
            "<urn:b> <urn:p> ?x { ?s <urn:k> <urn:k> OPTIONAL { ?s <urn:q> ?x } }",
            2,
        ),
        // The limit counts the rows of all subjects.
        (
            "?s <urn:k> <urn:k> { SELECT ?s { ?s <urn:q> ?x } ORDER BY ?x LIMIT 1 }",
            1,
        ),
    ] {
        let query = format!("SELECT * {{ {query} }}");
        assert_eq!(same_rows(&data, &query).len(), expected, "{query}");
    }
}

#[test]
fn a_random_value_of_a_subquery_is_made_once() {
    for value in [
        "RAND()",
        "UUID()",
        "STRUUID()",
        "BNODE()",
        "SHA1(STR(RAND()))",
    ] {
        let query = format!(
            "SELECT DISTINCT ?r {{ ?s <urn:k> ?k ; <urn:p> ?x \
             {{ SELECT ?s ({value} AS ?r) {{ ?s <urn:k> <urn:k> }} }} FILTER(?s = <urn:a>) }}"
        );
        let (rows, _) = answer(&QueryEvaluator::new(), &few(), &query, None);
        assert_eq!(rows.len(), 1, "{query}");
    }
}

/// A group makes its values once for each of its own rows, not for each row that it fits.
#[test]
fn a_random_value_of_a_group_is_made_once() {
    for value in ["UUID()", "STRUUID()", "RAND()", "BNODE()", "STR(UUID())"] {
        for group in [
            format!("?s <urn:p> 1 OPTIONAL {{ ?s <urn:k> ?k }} BIND({value} AS ?u)"),
            format!("?s <urn:p> 1 MINUS {{ ?s <urn:q> 2 ; <urn:q> 3 }} BIND({value} AS ?u)"),
            format!("?s <urn:p> 1 BIND({value} AS ?u)"),
        ] {
            for query in [
                format!("SELECT DISTINCT ?u {{ VALUES ?s {{ <urn:a> <urn:a> }} {{ {group} }} }}"),
                format!(
                    "SELECT DISTINCT ?u {{ VALUES ?s {{ <urn:a> <urn:a> }} OPTIONAL {{ {group} }} }}"
                ),
            ] {
                let (rows, _) = answer(&QueryEvaluator::new(), &few(), &query, None);
                assert_eq!(rows.len(), 1, "{query}");
            }
        }
    }
}

/// The graph is part of the key, and terms that are equal are two keys.
#[test]
fn a_key_is_the_graph_and_the_term() {
    let mut data = many();
    for (graph, count) in [("g1", 3), ("g2", 5)] {
        data.extend((0..count).map(|number| Quad {
            graph_name: name(graph).into(),
            ..quad(&format!("s{number}"), "in", Literal::from(number))
        }));
    }
    data.insert(&quad("one", "size", Literal::from(1)));
    data.insert(&quad(
        "two",
        "size",
        Literal::new_typed_literal("01", xsd::INTEGER),
    ));
    let per_graph = "SELECT ?g (COUNT(?s) AS ?n) { GRAPH ?g { ?s <urn:in> ?x } } GROUP BY ?g";
    let query = format!("SELECT ?g ?n {{ GRAPH ?g {{ ?y <urn:in> ?z }} {{ {per_graph} }} }}");
    assert_eq!(same_rows(&data, &query).len(), 8);
    let per_size = "SELECT ?size (COUNT(?s) AS ?n) { ?s <urn:size> ?size } GROUP BY ?size";
    let query = format!("SELECT * {{ VALUES ?size {{ 1 01 1 01 UNDEF }} {{ {per_size} }} }}");
    assert_eq!(same_rows(&data, &query).len(), 6);
}

/// A function of the user in a subquery runs once for each row of the subquery.
#[test]
fn a_function_in_a_subquery_runs_as_often_as_alone() {
    let data = many();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&calls);
    let evaluator = QueryEvaluator::new().with_custom_function(name("f"), move |arguments| {
        counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        arguments.first().cloned()
    });
    for subquery in [
        "SELECT ?s (COUNT(<urn:f>(?x)) AS ?n) { ?s <urn:value> ?x } GROUP BY ?s",
        "SELECT ?s (<urn:f>(?x) AS ?n) { ?s <urn:value> ?x }",
        "SELECT ?s (COUNT(*) AS ?n) { ?s <urn:value> ?x FILTER(<urn:f>(?x) != 0) } GROUP BY ?s",
    ] {
        for outside in [
            "?s <urn:kind> <urn:rare>",
            "?s <urn:kind> ?kind ; <urn:value> ?y",
        ] {
            for query in [
                format!("SELECT * {{ {outside} {{ {subquery} }} }}"),
                format!("SELECT * {{ {outside} OPTIONAL {{ {subquery} }} }}"),
            ] {
                calls.store(0, std::sync::atomic::Ordering::Relaxed);
                answer(&evaluator, &data, &query, None);
                let calls = calls.load(std::sync::atomic::Ordering::Relaxed);
                assert_eq!(calls, 4000, "{query}");
            }
        }
    }
}

/// The same sequence of queries in each run.
struct Queries(u64);

impl Queries {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % 1_000_003).unwrap() % limit
    }

    fn one_of<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }

    fn variable(&mut self) -> &'static str {
        self.one_of(&["?a", "?b", "?c", "?d"])
    }

    fn data(&mut self) -> Dataset {
        (0..20)
            .map(|_| {
                let object = match self.below(6) {
                    0 => Term::from(Literal::from(1)),
                    1 => Literal::new_typed_literal("01", xsd::INTEGER).into(),
                    2 => Literal::from("x").into(),
                    _ => name(self.one_of(&["s0", "s1", "s2", "s3"])).into(),
                };
                let subject = self.one_of(&["s0", "s1", "s2", "s3"]);
                let mut quad = quad(subject, self.one_of(&["p", "q", "r"]), object);
                quad.graph_name = match self.below(6) {
                    0 => name("g").into(),
                    1 => name("s1").into(),
                    _ => GraphName::DefaultGraph,
                };
                quad
            })
            .collect()
    }

    fn triple(&mut self) -> String {
        let subject = self.one_of(&["?a", "?b", "?c", "?d", "<urn:s1>"]);
        let predicate = self.one_of(&["<urn:p>", "<urn:q>", "<urn:r>"]);
        let object = self.one_of(&["?a", "?b", "?c", "?d", "<urn:s1>", "1"]);
        format!("{subject} {predicate} {object} .")
    }

    fn condition(&mut self) -> String {
        let (one, other) = (self.variable(), self.variable());
        match self.below(5) {
            0 => format!("{one} = {other}"),
            1 => format!("{one} != {other}"),
            2 => format!("BOUND({one})"),
            3 => format!("!BOUND({one})"),
            _ => format!("isIRI({one})"),
        }
    }

    fn subquery(&mut self, depth: usize) -> String {
        let (key, value) = (self.variable(), self.variable());
        let group = self.group(depth);
        let end = self.one_of(&["", "", "", "ORDER BY ?a ?b ?c ?d"]);
        let distinct = self.one_of(&["", "", "DISTINCT"]);
        match self.below(6) {
            0 | 1 => format!("{{ SELECT {distinct} {key} {value} {{ {group} }} {end} }}"),
            2 | 3 => format!(
                "{{ SELECT {distinct} {key} (COUNT({value}) AS ?n) {{ {group} }} GROUP BY {key} }}"
            ),
            4 => format!(
                "{{ SELECT {key} (COUNT(DISTINCT {value}) AS ?m) {{ {group} }} GROUP BY {key} {value} }}"
            ),
            _ => format!("{{ SELECT (COUNT({value}) AS ?n) {{ {group} }} }}"),
        }
    }

    /// Every row has a value for the first variable that the subquery returns, and some rows
    /// have none for the second.
    fn subquery_with_gaps(&mut self) -> String {
        let (key, other) = (self.variable(), self.variable());
        let predicate = self.one_of(&["<urn:p>", "<urn:q>", "<urn:r>"]);
        let group = match self.below(3) {
            0 => format!("{{ {key} {predicate} {other} }} UNION {{ {key} ?f ?h }}"),
            1 => format!("{key} ?f ?h OPTIONAL {{ {key} {predicate} {other} }}"),
            _ => format!("VALUES ?w {{ UNDEF <urn:s1> <urn:s2> }} {key} {predicate} ?h")
                .replace("?w", if key == other { "?w" } else { other }),
        };
        match self.below(2) {
            0 => format!("{{ SELECT DISTINCT {key} {other} {{ {group} }} }}"),
            _ => format!(
                "{{ SELECT {key} {other} (COUNT(*) AS ?n) {{ {group} }} GROUP BY {key} {other} }}"
            ),
        }
    }

    /// Rows that share a key, some of them without a value for it, and a subquery that returns the
    /// key. It can calculate a variable that the rows outside have too.
    fn shared_keys(&mut self) -> String {
        let (key, other) = (self.variable(), self.variable());
        let predicate = self.one_of(&["<urn:p>", "<urn:q>", "<urn:r>"]);
        let outside = match self.below(5) {
            0 => format!("?h ?i {key} ."),
            1 => format!("?h ?i ?j OPTIONAL {{ ?h {predicate} {key} }}"),
            2 => format!("VALUES {key} {{ <urn:s1> <urn:s1> UNDEF <urn:s2> <urn:s2> UNDEF 1 01 }}"),
            3 => format!("GRAPH {key} {{ ?h ?i ?j }}"),
            _ => format!("{{ SELECT {key} {{ ?h ?i {key} }} LIMIT 100 }}"),
        };
        let outside = match self.below(4) {
            0 => format!("{outside} OPTIONAL {{ {key} {predicate} {other} }}"),
            1 => format!("{outside} BIND(1 AS ?n)"),
            _ => outside,
        };
        let group = self.group(1);
        let own = match self.below(6) {
            0 => format!("SELECT {key} (COUNT(?x) AS ?n) {{ {key} ?f ?x {group} }} GROUP BY {key}"),
            1 => {
                let distinct = self.one_of(&["", "DISTINCT"]);
                format!(
                    "SELECT {distinct} {key} (MAX(?x) AS {other}) {{ {key} ?f ?x }} GROUP BY {key}"
                )
            }
            2 => format!(
                "SELECT {key} (STR(?x) AS ?n) {{ {key} {predicate} ?x MINUS {{ {group} }} }}"
            ),
            3 => format!("SELECT DISTINCT {key} {other} {{ {key} {predicate} ?x {group} }}"),
            4 => format!(
                "SELECT {key} (COUNT(*) AS ?n) {{ GRAPH {key} {{ ?x {predicate} ?y }} }} GROUP BY {key}"
            ),
            _ => format!(
                "SELECT {key} ?n {{ {key} ?f ?y {{ SELECT {key} (COUNT(?x) AS ?n) {{ {key} ?f ?x \
                 FILTER({}) }} GROUP BY {key} }} }}",
                self.condition()
            ),
        };
        // The same name twice in a SELECT is no query, and is left out.
        match self.below(4) {
            0 => format!("{outside} OPTIONAL {{ {own} }}"),
            1 => format!("{{ {own} }} {outside}"),
            2 => format!("GRAPH ?g {{ {outside} {{ {own} }} }}"),
            _ => format!("{outside} {{ {own} }}"),
        }
    }

    fn group(&mut self, depth: usize) -> String {
        if depth == 0 {
            return self.triple();
        }
        let one = self.group(depth - 1);
        match self.below(17) {
            0 => format!("{one} {}", self.triple()),
            10 => format!(
                "{one} VALUES ({} ?e) {{ (UNDEF 1) (<urn:s1> 1) (<urn:s2> UNDEF) }}",
                self.variable()
            ),
            11 | 12 => format!("{one} {}", self.subquery_with_gaps()),
            1 => format!("{one} OPTIONAL {{ {} }}", self.group(depth - 1)),
            2 => format!("{one} OPTIONAL {{ {} }}", self.subquery(depth - 1)),
            3 => format!("{{ {one} }} UNION {{ {} }}", self.group(depth - 1)),
            4 => format!("{one} MINUS {{ {} }}", self.subquery(depth - 1)),
            7 => format!("{one} {{ {} }}", self.group(depth - 1)),
            8 => format!("{one} MINUS {{ {} }}", self.group(depth - 1)),
            9 => {
                let graph = self.one_of(&["<urn:g>", "?a", "?g"]);
                format!("{one} GRAPH {graph} {{ {} }}", self.group(depth - 1))
            }
            5 => format!("{one} FILTER({})", self.condition()),
            6 => format!("{one} BIND(STR({}) AS ?e{depth})", self.variable()),
            _ => format!("{one} {}", self.subquery(depth - 1)),
        }
    }
}

#[test]
fn random_subqueries_give_the_rows_of_the_whole_subquery() {
    same_rows_as_alone(|queries| queries.group(3));
}

#[test]
fn random_subqueries_for_keys_that_repeat_give_the_rows_of_the_whole_subquery() {
    same_rows_as_alone(Queries::shared_keys);
}

fn same_rows_as_alone(group: impl Fn(&mut Queries) -> String) {
    let rounds = std::env::var("SUBQUERY_ROUNDS").map_or(1500, |rounds| rounds.parse().unwrap());
    let mut queries = Queries(0x9E37_79B9_7F4A_7C15);
    let (optimized, alone) = (
        QueryEvaluator::new(),
        QueryEvaluator::new().without_optimizations(),
    );
    let mut with_rows = 0;
    for round in 0..rounds {
        let data = queries.data();
        // A BIND of a name that the group has already is no query.
        let query = format!("SELECT * {{ {} }}", group(&mut queries));
        let Ok(spargebra::Query::Select { pattern, .. }) =
            spargebra::SparqlParser::new().parse_query(&query)
        else {
            continue;
        };
        let mut gives = vec![None];
        // The optimizer takes a given value as known in a subquery that does not return it, so
        // a FILTER on it there differs. No loop join is needed for that.
        let has_filter = query.contains("FILTER");
        pattern.on_in_scope_variable(|variable| {
            if variable.as_str() == "a" && gives.len() == 1 && !has_filter {
                gives.push(Some(("a", Term::from(name("s1")))));
            }
        });
        for given in gives {
            let (rows, _) = answer(&optimized, &data, &query, given.clone());
            let (expected, _) = answer(&alone, &data, &query, given.clone());
            with_rows += usize::from(!rows.is_empty());
            assert_eq!(
                rows, expected,
                "round {round}, given {given:?}: {query}\n{data}"
            );
        }
    }
    assert!(with_rows > rounds / 4, "only {with_rows} queries gave rows");
}
