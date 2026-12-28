//! The spelling of language tags, in memory and on disk alike: each statement keeps the
//! first one it was added with, in every index, through every way to change a store.
use super::*;
use std::collections::HashMap;

/// bounded: the statements of one test. A quad as key ignores the case of a tag.
type Expected = HashMap<Quad, String>;

const LONG: &str = "a text of more than fifteen bytes";
/// Short and long tags, each with three spellings.
const TAGS: [[&str; 3]; 2] = [
    ["en-gb", "en-GB", "EN-gb"],
    [
        "sr-latn-rs-x-private",
        "sr-Latn-RS-x-Private",
        "SR-LATN-RS-X-PRIVATE",
    ],
];

/// A small generator with a fixed seed, so that a failure can be repeated.
struct Choices(u64);

impl Choices {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(limit).unwrap()).unwrap()
    }

    fn literal(&mut self) -> Literal {
        let value = ["x", LONG][self.below(2)];
        let tag = TAGS[self.below(2)][self.below(3)];
        #[cfg(feature = "rdf-12")]
        if self.below(4) == 0 {
            return Literal::new_directional_language_tagged_literal_unchecked(
                value,
                tag,
                BaseDirection::Rtl,
            );
        }
        Literal::new_language_tagged_literal_unchecked(value, tag)
    }

    fn quad(&mut self) -> Quad {
        let node = |index: usize| NamedNode::new_unchecked(format!("urn:n{index}"));
        let object: Term = match self.below(8) {
            0 => node(0).into(),
            #[cfg(feature = "rdf-12")]
            1 | 2 => Triple::new(node(0), node(1), self.literal()).into(),
            _ => self.literal().into(),
        };
        let graph = match self.below(3) {
            0 => GraphName::DefaultGraph,
            index => node(index).into(),
        };
        Quad::new(node(self.below(2)), node(self.below(2)), object, graph)
    }

    fn quads(&mut self) -> Vec<Quad> {
        (0..=self.below(12)).map(|_| self.quad()).collect()
    }
}

/// Every combination of bound terms, so every index, gives the expected spellings.
fn check(store: &Store, expected: &Expected) {
    store.validate().unwrap();
    assert_eq!(store.len().unwrap(), expected.len());
    for (quad, text) in expected {
        assert!(store.contains(quad).unwrap());
        for bound in 0..16 {
            let found = store
                .quads_for_pattern(
                    (bound & 1 != 0).then_some(quad.subject.as_ref()),
                    (bound & 2 != 0).then_some(quad.predicate.as_ref()),
                    (bound & 4 != 0).then_some(quad.object.as_ref()),
                    (bound & 8 != 0).then_some(quad.graph_name.as_ref()),
                )
                .map(Result::unwrap)
                .find(|found| found == quad)
                .expect("the statement is in every index");
            assert_eq!(&found.to_string(), text, "with bound terms {bound:04b}");
        }
    }
}

fn add(expected: &mut Expected, quads: &[Quad]) {
    for quad in quads {
        // `entry` keeps the first key too, but the text is what counts.
        expected
            .entry(quad.clone())
            .or_insert_with(|| quad.to_string());
    }
}

fn change(store: &Store, expected: &mut Expected, choices: &mut Choices) {
    match choices.below(9) {
        0 => {
            let quad = choices.quad();
            store.insert(&quad).unwrap();
            add(expected, &[quad]);
        }
        1 | 2 => {
            let quads = choices.quads();
            store.extend(quads.clone()).unwrap();
            add(expected, &quads);
        }
        3 => {
            let quad = choices.quad();
            store.remove(&quad).unwrap();
            expected.remove(&quad);
        }
        4 | 5 => {
            let mut pending = expected.clone();
            let mut transaction = store.start_transaction().unwrap();
            for _ in 0..3 {
                let quads = choices.quads();
                transaction.extend(&quads);
                add(&mut pending, &quads);
                let quad = choices.quad();
                transaction.remove(&quad);
                pending.remove(&quad);
                transaction.insert(&quad);
                add(&mut pending, &[quad]);
            }
            for found in &transaction {
                let found = found.unwrap();
                assert_eq!(pending.get(&found), Some(&found.to_string()));
            }
            // A transaction that is dropped changes nothing.
            if choices.below(3) > 0 {
                transaction.commit().unwrap();
                *expected = pending;
            }
        }
        6 | 7 => {
            let mut loader = store.bulk_loader();
            for _ in 0..3 {
                let quads = choices.quads();
                loader.load_quads(quads.clone()).unwrap();
                add(expected, &quads);
            }
            loader.commit().unwrap();
        }
        _ => {
            let graph = GraphName::from(NamedNode::new_unchecked("urn:n1"));
            store.clear_graph(graph.as_ref()).unwrap();
            expected.retain(|quad, _| quad.graph_name != graph);
        }
    }
}

#[test]
fn memory_keeps_the_first_spelling_of_each_statement() {
    let mut choices = Choices(1);
    for _ in 0..40 {
        let store = Store::new().unwrap();
        let mut expected = Expected::new();
        for _ in 0..20 {
            // A reader from before the change must not see it.
            let (before, snapshot) = (expected.clone(), store.iter());
            change(&store, &mut expected, &mut choices);
            check(&store, &expected);
            let seen: Expected = snapshot
                .map(Result::unwrap)
                .map(|quad| (quad.clone(), quad.to_string()))
                .collect();
            assert_eq!(seen, before);
        }
    }
}

#[test]
#[cfg(all(not(target_family = "wasm"), feature = "rocksdb"))]
fn disk_keeps_the_first_spelling_of_each_statement() {
    let mut choices = Choices(2);
    for _ in 0..6 {
        let directory = tempfile::TempDir::new().unwrap();
        let mut store = Store::open(directory.path()).unwrap();
        let mut expected = Expected::new();
        for step in 0..20 {
            let (before, snapshot) = (expected.clone(), store.iter());
            change(&store, &mut expected, &mut choices);
            check(&store, &expected);
            let seen: Expected = snapshot
                .map(Result::unwrap)
                .map(|quad| (quad.clone(), quad.to_string()))
                .collect();
            assert_eq!(seen, before);
            if step % 7 == 6 {
                store.optimize().unwrap();
                check(&store, &expected);
                store.flush().unwrap();
                drop(store);
                check(&Store::open_read_only(directory.path()).unwrap(), &expected);
                store = Store::open(directory.path()).unwrap();
                check(&store, &expected);
            }
        }
    }
}
