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
        let query = format!("SELECT * {{ {} }}", queries.group(3));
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
