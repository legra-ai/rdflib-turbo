use std::collections::HashSet;

use oxigraph::model::*;
use oxigraph::store::Store;
use oxrdf::GeneralizedDataset;

use super::super::{
    BorrowedInference, InferenceOptions, expand, expand_delta, expand_into, scoped,
};
use super::InferenceOutput;

const EX: &str = "urn:publication:";
const INVERSE: &str = "http://www.w3.org/2002/07/owl#inverseOf";
const SUB_PROPERTY: &str = "http://www.w3.org/2000/01/rdf-schema#subPropertyOf";

fn iri(name: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("{EX}{name}"))
}

fn quad(s: impl Into<Term>, p: NamedNode, o: impl Into<Term>, g: &GraphName) -> GeneralizedQuad {
    GeneralizedQuad::new(s, p, o, g.clone())
}

/// `a p "value"` reaches `a s "value"` only through literal-subject statements.
fn source(graph: &GraphName) -> Vec<GeneralizedQuad> {
    let value = Literal::new_simple_literal("value");
    let inverse = NamedNode::new_unchecked(INVERSE);
    let sub_property = NamedNode::new_unchecked(SUB_PROPERTY);
    vec![
        quad(iri("a"), iri("p"), value, graph),
        quad(iri("p"), inverse.clone(), iri("q"), graph),
        quad(iri("q"), sub_property, iri("r"), graph),
        quad(iri("r"), inverse, iri("s"), graph),
        // A caller's own generalized statement is never withdrawn.
        quad(
            Literal::new_simple_literal("mine"),
            iri("p"),
            iri("a"),
            graph,
        ),
    ]
}

#[derive(Clone, Copy, Debug)]
enum Owner {
    Dataset,
    Store,
    Scoped,
    Borrowed,
}

fn added(
    owner: Owner,
    mode: &str,
    output: InferenceOutput,
    destination: &GraphName,
) -> HashSet<GeneralizedQuad> {
    let options = InferenceOptions {
        output,
        ..Default::default()
    };
    let input = GraphName::DefaultGraph;
    let base = source(&input);
    let all: HashSet<GeneralizedQuad> = match owner {
        Owner::Dataset => {
            let mut data = GeneralizedDataset::from_iter(base.iter().cloned());
            if destination.is_default_graph() {
                expand(&mut data, mode, options.into()).unwrap();
            } else {
                expand_into(&mut data, mode, destination.clone(), options.into()).unwrap();
            }
            data.iter().map(GeneralizedQuadRef::into_owned).collect()
        }
        Owner::Store | Owner::Scoped => {
            let store = Store::new().unwrap();
            let mut transaction = store.start_transaction().unwrap();
            for quad in &base {
                transaction.insert_generalized(quad);
            }
            let scope = matches!(owner, Owner::Scoped).then_some(input);
            scoped::expand(
                &mut transaction,
                mode,
                scope,
                destination.clone(),
                options.into(),
            )
            .unwrap();
            transaction
                .generalized_quads_for_pattern(None, None, None, None)
                .collect::<Result<_, _>>()
                .unwrap()
        }
        Owner::Borrowed => {
            let data = GeneralizedDataset::from_iter(base.iter().cloned());
            let mut borrowed = BorrowedInference::new(&data, destination.clone());
            borrowed.expand(mode, options.into()).unwrap();
            let delta = borrowed.into_delta();
            base.iter()
                .cloned()
                .chain(delta.additions().map(GeneralizedQuadRef::into_owned))
                .collect()
        }
    };
    let base: HashSet<_> = base.into_iter().collect();
    assert!(base.is_subset(&all), "{owner:?} {mode} lost caller data");
    all.difference(&base).cloned().collect()
}

#[test]
fn ordinary_output_is_the_generalized_closure_without_literal_subjects() {
    let inferred = GraphName::from(iri("inferred"));
    for owner in [Owner::Dataset, Owner::Store, Owner::Scoped, Owner::Borrowed] {
        for mode in ["rdfs", "owlrl", "both"] {
            for destination in [GraphName::DefaultGraph, inferred.clone()] {
                let generalized = added(owner, mode, InferenceOutput::Generalized, &destination);
                let ordinary = added(owner, mode, InferenceOutput::Ordinary, &destination);
                let asserted: HashSet<_> = source(&destination).into_iter().collect();
                let expected: HashSet<_> = generalized
                    .iter()
                    .filter(|quad| !quad.subject.is_literal() && !asserted.contains(*quad))
                    .cloned()
                    .collect();
                assert_eq!(ordinary, expected, "{owner:?} {mode} {destination}");
                assert!(ordinary.len() < generalized.len());
                // A separate scoped destination is not a source of later rounds.
                if mode != "rdfs"
                    && (destination.is_default_graph() || !matches!(owner, Owner::Scoped))
                {
                    let value = Literal::new_simple_literal("value");
                    assert!(ordinary.contains(&quad(iri("a"), iri("s"), value, &destination)));
                }
            }
        }
    }
}

#[test]
fn ordinary_delta_is_saturated_and_excludes_withdrawn_statements() {
    let options = InferenceOptions {
        output: InferenceOutput::Ordinary,
        ..Default::default()
    };
    for destination in [None, Some(GraphName::from(iri("inferred")))] {
        let mut data = GeneralizedDataset::from_iter(source(&GraphName::DefaultGraph));
        let (delta, _) =
            expand_delta(&mut data, "owlrl", destination.clone(), options.into()).unwrap();
        assert!(!delta.is_empty());
        assert!(delta.iter().all(|quad| !quad.subject.is_literal()));
        let (again, _) = expand_delta(&mut data, "owlrl", destination, options.into()).unwrap();
        assert!(again.is_empty());
    }
}

#[test]
fn output_names_are_a_closed_set() {
    assert_eq!(
        InferenceOutput::parse("ordinary").unwrap(),
        InferenceOutput::Ordinary
    );
    assert_eq!(
        InferenceOutput::parse("generalized").unwrap(),
        InferenceOutput::default()
    );
    assert!(InferenceOutput::parse("everything").is_err());
}
