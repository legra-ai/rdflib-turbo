use std::cell::Cell;

use super::*;
use crate::path::Path;

/// A dataset that counts its pattern reads.
struct CountingGraph {
    data: Dataset,
    reads: Cell<usize>,
}

impl GraphRead for CountingGraph {
    fn selected_focus_source(&self) -> Option<&dyn crate::SelectedFocusSource> {
        None
    }
    fn selected_value_source(&self) -> Option<&dyn crate::SelectedValueSource> {
        None
    }
    fn boolean_object_state(
        &self,
        _row: &oxigraph::model::GeneralizedQuad,
    ) -> Result<Option<crate::BuiltinBooleanState>> {
        Ok(None)
    }
    fn matching_quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
        graph: Option<GraphNameRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a> {
        self.reads.set(self.reads.get() + 1);
        self.data
            .matching_quads(subject, predicate, object, graph)
            .collect::<Vec<_>>()
            .into_iter()
    }
    fn named_graphs(&self) -> impl Iterator<Item = Result<NamedOrBlankNode>> + '_ {
        self.data.named_graphs()
    }
    fn contains_named_graph(&self, graph: &NamedOrBlankNode) -> Result<bool> {
        self.data.contains_named_graph(graph)
    }
}

fn node(index: usize) -> Term {
    Term::from(iri("urn:n", &index.to_string()))
}

fn predicate(name: &str) -> Path {
    Path::Predicate(iri("urn:", name))
}

#[test]
fn closures_over_a_tree_read_each_node_once() {
    // A binary tree of 2,047 nodes: walking each closure to the root reads
    // about 20,000 nodes; reusing the walks reads each node once.
    let mut text = String::new();
    for index in 1..2047 {
        text.push_str(&format!(
            "<urn:n{index}> <urn:up> <urn:n{}> .\n",
            (index - 1) / 2
        ));
    }
    let data = CountingGraph {
        data: parse(&text, oxigraph::io::RdfFormat::NTriples, None).unwrap(),
        reads: Cell::new(0),
    };
    let path = Path::ZeroOrMore(Box::new(predicate("up")));
    let mut evaluation = Evaluation::new(15);
    let mut values = 0;
    for index in 0..2047 {
        values += evaluation.values(&path, &data, &node(index)).unwrap().len();
    }
    assert_eq!(
        values,
        (0..2047)
            .map(|index: usize| (index + 1).ilog2() as usize + 1)
            .sum::<usize>()
    );
    assert!(
        data.reads.get() <= 2047,
        "{} reads for 2,047 nodes",
        data.reads.get()
    );
}

/// A deterministic pseudo-random graph over `nodes` nodes and two predicates,
/// with cycles, self-loops, diamonds and literal ends.
fn random_graph(seed: u64, nodes: usize, edges: usize) -> Dataset {
    let mut state = seed;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((state >> 33) as usize) % bound
    };
    let mut text = String::new();
    for _ in 0..edges {
        let subject = next(nodes);
        let name = if next(2) == 0 { "p" } else { "q" };
        if next(8) == 0 {
            text.push_str(&format!(
                "<urn:n{subject}> <urn:{name}> \"v{}\" .\n",
                next(4)
            ));
        } else {
            text.push_str(&format!(
                "<urn:n{subject}> <urn:{name}> <urn:n{}> .\n",
                next(nodes)
            ));
        }
    }
    parse(&text, oxigraph::io::RdfFormat::NTriples, None).unwrap()
}

#[test]
fn memoised_closures_equal_streamed_closures() {
    let steps = [
        predicate("p"),
        Path::Inverse(Box::new(predicate("p"))),
        Path::Alternative(vec![predicate("p"), predicate("q")]),
        Path::Sequence(vec![predicate("p"), predicate("q")]),
        Path::ZeroOrOne(Box::new(predicate("q"))),
        Path::Inverse(Box::new(Path::Alternative(vec![
            predicate("q"),
            Path::ZeroOrMore(Box::new(predicate("p"))),
        ]))),
    ];
    for seed in 0..12 {
        let data = random_graph(seed, 40, 70);
        for step in &steps {
            for path in [
                Path::ZeroOrMore(Box::new(step.clone())),
                Path::OneOrMore(Box::new(step.clone())),
            ] {
                for budget in [usize::MAX, 4096] {
                    let mut evaluation = Evaluation::new(15);
                    evaluation.closures = super::path_closure::ClosureMemos::with_budget(budget);
                    for index in (0..42).chain(0..42) {
                        let focus = node(index);
                        let memoised = evaluation.values(&path, &data, &focus).unwrap();
                        let streamed = path.values(&data, &focus).unwrap();
                        assert_eq!(memoised.to_vec(), streamed, "seed {seed} at {focus}");
                    }
                    if budget == 4096 {
                        assert!(evaluation.closures.exhausted());
                    }
                }
            }
        }
    }
}

#[test]
fn gathered_values_equal_walked_sets() {
    let paths = [
        predicate("p"),
        Path::Inverse(Box::new(predicate("p"))),
        Path::Alternative(vec![predicate("p"), predicate("q"), predicate("p")]),
        Path::Sequence(vec![predicate("p"), predicate("q"), predicate("p")]),
        Path::Sequence(vec![
            Path::Inverse(Box::new(predicate("q"))),
            Path::ZeroOrMore(Box::new(predicate("p"))),
        ]),
        Path::ZeroOrOne(Box::new(Path::Alternative(vec![
            predicate("q"),
            predicate("p"),
        ]))),
        Path::Inverse(Box::new(Path::Sequence(vec![
            predicate("p"),
            Path::ZeroOrOne(Box::new(predicate("q"))),
        ]))),
    ];
    for seed in 0..12 {
        let data = random_graph(seed, 30, 80);
        for path in &paths {
            for index in 0..32 {
                let focus = node(index);
                let mut walked: Vec<Term> = path.step(&data, &focus).unwrap().into_iter().collect();
                crate::observed_values::sort_rendered(&mut walked);
                assert_eq!(
                    path.values(&data, &focus).unwrap(),
                    walked,
                    "seed {seed} at {focus}"
                );
            }
        }
    }
}
