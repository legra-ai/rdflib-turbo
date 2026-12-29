//! Conversions are counted, not timed; the result must not depend on the limit.
use std::collections::HashSet;
use std::sync::Arc;

use oxigraph::model::{GeneralizedDataset, GeneralizedQuad, GraphName, Literal, NamedNode};

use super::converted::ConvertedLiterals;
use super::substitute_with;
use crate::inference::diagnostic_datatypes::LexicalContext;

const STATEMENTS: usize = 40;

fn typed(value: &str, datatype: &str) -> Literal {
    Literal::new_typed_literal(
        value,
        NamedNode::new(format!("http://www.w3.org/2001/XMLSchema#{datatype}")).unwrap(),
    )
}

/// The same number with so many zeros in front that its conversion is kept.
fn long(value: &str, datatype: &str) -> Literal {
    typed(&format!("{}{value}", "0".repeat(64)), datatype)
}

/// Every literal is the object of `STATEMENTS` statements.
fn graph(literals: &[Literal]) -> GeneralizedDataset {
    literals
        .iter()
        .enumerate()
        .flat_map(|(index, literal)| {
            (0..STATEMENTS).map(move |subject| {
                GeneralizedQuad::new(
                    NamedNode::new(format!("urn:s{index}-{subject}")).unwrap(),
                    NamedNode::new("urn:p").unwrap(),
                    literal.clone(),
                    GraphName::DefaultGraph,
                )
            })
        })
        .collect()
}

fn run(literals: &[Literal], limit: usize) -> (HashSet<GeneralizedQuad>, Arc<ConvertedLiterals>) {
    let mut data = graph(literals);
    let values = Arc::new(ConvertedLiterals::with_limit(
        LexicalContext::default(),
        limit,
    ));
    let mut transaction = data.transaction();
    substitute_with(&mut transaction, &values).unwrap();
    transaction.commit();
    (data.iter().map(|quad| quad.into_owned()).collect(), values)
}

fn long_literals() -> Vec<Literal> {
    vec![
        long("1", "integer"),
        long("01", "integer"),
        long("1.0", "decimal"),
        long("2", "int"),
        long("x", "integer"),
    ]
}

fn short_literals() -> Vec<Literal> {
    vec![
        typed("1", "integer"),
        typed("true", "boolean"),
        typed("NaN", "double"),
        typed("x", "integer"),
    ]
}

#[test]
fn each_distinct_long_literal_is_converted_once_however_often_it_occurs() {
    let literals = long_literals();
    let (result, values) = run(&literals, usize::MAX);
    assert_eq!(values.conversions(), literals.len());
    // The three spellings of one replace each other.
    assert_eq!(result.len(), (3 * 3 + 2) * STATEMENTS);
}

#[test]
fn short_literals_are_converted_each_time_and_take_no_memory() {
    let (result, values) = run(&short_literals(), usize::MAX);
    assert_eq!(values.bytes(), 0);
    assert!(values.conversions() >= short_literals().len() * STATEMENTS);
    // The two spellings of one replace each other.
    assert_eq!(result.len(), (2 * 2 + 2) * STATEMENTS);
}

#[test]
fn a_full_memory_limit_converts_again_and_gives_the_same_result() {
    let literals = [long_literals(), short_literals()].concat();
    let (expected, unlimited) = run(&literals, usize::MAX);
    // Long and short spellings of one replace each other as well.
    assert_eq!(expected.len(), (5 * 5 + 4) * STATEMENTS);
    for limit in [0, unlimited.bytes() / 2, unlimited.bytes()] {
        let (result, values) = run(&literals, limit);
        assert_eq!(result, expected, "limit {limit}");
        assert!(values.bytes() <= limit, "limit {limit}");
        if limit < unlimited.bytes() {
            assert!(
                values.conversions() > unlimited.conversions(),
                "limit {limit}"
            );
        }
    }
}

#[test]
fn a_literal_larger_than_the_limit_does_not_stop_smaller_ones_from_being_kept() {
    let longest = typed(&"7".repeat(3000), "integer");
    let short = long_literals().remove(0);
    let values = ConvertedLiterals::with_limit(LexicalContext::default(), 2000);
    // bounded: two fixed literals, asked twice.
    for literal in [&longest, &short, &longest, &short] {
        assert!(values.class(literal).unwrap().into_key().is_some());
    }
    assert_eq!(values.conversions(), 3);
}
