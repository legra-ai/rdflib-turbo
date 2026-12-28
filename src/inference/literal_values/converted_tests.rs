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

fn literals() -> Vec<Literal> {
    vec![
        typed("1", "integer"),
        typed("01", "integer"),
        typed("1.0", "decimal"),
        typed("2", "int"),
        typed("NaN", "double"),
        typed("x", "integer"),
        typed("true", "boolean"),
    ]
}

#[test]
fn each_distinct_literal_is_converted_once_however_often_it_occurs() {
    let literals = literals();
    let (result, values) = run(&literals, usize::MAX);
    assert_eq!(values.conversions(), literals.len());
    // The four spellings of one replace each other: 4 literals x 40 subjects x 4 spellings.
    assert_eq!(result.len(), (4 * 4 + 3) * STATEMENTS);
}

#[test]
fn a_full_memory_limit_converts_again_and_gives_the_same_result() {
    let literals = literals();
    let (expected, unlimited) = run(&literals, usize::MAX);
    for limit in [0, unlimited.bytes() / 2, unlimited.bytes()] {
        let (result, values) = run(&literals, limit);
        assert_eq!(result, expected, "limit {limit}");
        assert!(values.bytes() <= limit, "limit {limit}");
        if limit < unlimited.bytes() {
            assert!(values.conversions() > literals.len(), "limit {limit}");
        }
    }
}

#[test]
fn a_literal_larger_than_the_limit_does_not_stop_smaller_ones_from_being_kept() {
    let long = typed(&"7".repeat(3000), "integer");
    let short = typed("1", "integer");
    let values = ConvertedLiterals::with_limit(LexicalContext::default(), 2000);
    // bounded: two fixed literals, asked twice.
    for literal in [&long, &short, &long, &short] {
        assert!(values.class(literal).unwrap().into_key().is_some());
    }
    assert_eq!(values.conversions(), 3);
}
