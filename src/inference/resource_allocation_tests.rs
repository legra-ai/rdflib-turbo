//! One-time resource seeding must share repeated source lexical owners.
use super::*;
use crate::allocation_tests::{RequestedAllocation, measure_requested};
use crate::inference::backend::TransactionGraph;
use oxigraph::store::Store;

fn measured_seeding(bytes: usize) -> RequestedAllocation {
    let store = Store::new().unwrap();
    let literal = Literal::new_simple_literal("x".repeat(bytes));
    for index in 0..32 {
        store
            .insert(&Quad::new(
                NamedNode::new(format!("urn:seed:s{index}")).unwrap(),
                NamedNode::new("urn:seed:p").unwrap(),
                literal.clone(),
                GraphName::DefaultGraph,
            ))
            .unwrap();
    }
    let mut transaction = store.start_transaction().unwrap();
    let graph = TransactionGraph {
        transaction: &mut transaction,
        destination: NamedNode::new("urn:seed:inferred").unwrap().into(),
    };
    let (pending, allocation) = measure_requested(|| {
        let mut pending = Pending::default();
        seed_resources(&graph, &mut pending).unwrap();
        pending
    });
    assert_eq!(pending.len(), 33);
    assert_eq!(
        pending
            .heads()
            .filter(|head| head.subject.is_literal())
            .count(),
        1
    );
    allocation
}

#[test]
#[ignore = "isolated allocation regression on the actual native resource-seeding route"]
fn resource_seeding_shares_repeated_source_lexical_payload() {
    let short = measured_seeding(64);
    let long = measured_seeding(65536);
    let growth = long.allocated.saturating_sub(short.allocated);
    println!("RESOURCE_WORD_GROWTH {growth} short={short:?} long={long:?}");
    assert!(
        growth <= 2 * (65536 - 64) + 16384,
        "resource initialization copied the same source word per row: {growth}"
    );
}
