//! Shared initialization preserves full terms, source scope and owner lifetime.
use super::*;
use crate::inference::backend::TransactionGraph;
use crate::inference::pending::Head;
use oxigraph::store::Store;

#[test]
fn native_resource_heads_preserve_initial_terms_and_outlive_the_source() {
    let subjects = [
        Term::from(iri("urn:seed:", "s")),
        Term::from(BlankNode::new_unchecked("seed")),
        Term::from(Literal::new_simple_literal("subject")),
        Term::from(Triple::new(
            iri("urn:seed:", "quoted-subject"),
            iri("urn:seed:", "quoted-predicate"),
            Literal::new_simple_literal("quoted-object"),
        )),
    ];
    let objects = [
        Literal::new_simple_literal("same"),
        Literal::new_typed_literal("same", iri(XSD, "string")),
        Literal::new_language_tagged_literal("same", "en").unwrap(),
        Literal::new_typed_literal("01", iri(XSD, "integer")),
    ];
    // bounded: sixteen full-term statements and one duplicate in another graph.
    let mut rows = Vec::new();
    for subject in subjects {
        for (index, object) in objects.iter().enumerate() {
            rows.push(GeneralizedQuad::new(
                subject.clone(),
                if index % 2 == 0 {
                    Term::from(iri("urn:seed:", "p"))
                } else {
                    Term::from(Literal::new_simple_literal("predicate"))
                },
                object.clone(),
                if index % 2 == 0 {
                    GraphName::DefaultGraph
                } else {
                    iri("urn:seed:", "named").into()
                },
            ));
        }
    }
    let mut duplicate = rows[0].clone();
    duplicate.graph_name = BlankNode::new_unchecked("source-graph").into();
    rows.push(duplicate);
    let expected = rows
        .iter()
        .flat_map(|row| [row.subject.clone(), row.object.clone()])
        .map(|term| triple(term, iri(RDF, "type"), iri(RDFS, "Resource")))
        .collect::<HashSet<_>>();
    assert_eq!(CompiledRule::resource_initialization().unwrap().len(), 1);
    let pending = {
        let store = Store::new().unwrap();
        for row in &rows {
            store.insert_generalized(row).unwrap();
        }
        let mut transaction = store.start_transaction().unwrap();
        let graph = TransactionGraph {
            transaction: &mut transaction,
            destination: iri("urn:seed:", "inferred").into(),
        };
        let before = graph
            .transaction
            .generalized_quads_for_pattern(None, None, None, None)
            .map(|row| row.unwrap())
            .collect::<HashSet<_>>();
        let mut pending = Pending::default();
        seed_resources(&graph, &mut pending).unwrap();
        let after = graph
            .transaction
            .generalized_quads_for_pattern(None, None, None, None)
            .map(|row| row.unwrap())
            .collect::<HashSet<_>>();
        assert_eq!(before, after, "initialization must stage its heads");
        pending
    };
    let mut actual = HashSet::new();
    for head in pending.into_heads() {
        assert!(matches!(&head, Head::Native(_)));
        actual.insert(head.as_ref().into_owned());
    }
    assert_eq!(actual, expected);
    assert!(
        !actual
            .iter()
            .any(|head| head.subject == Term::from(iri(RDFS, "Resource"))),
        "initialization must not type terms introduced by its own output"
    );
}
