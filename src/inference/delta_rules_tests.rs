//! Delta-driven rounds conclude exactly what complete evaluation would add.
use std::cell::Cell;

use oxigraph::sparql::{PreparedSparqlQuery, QueryResults, SparqlEvaluator};
use oxrdf::GeneralizedDataset;
use rdf_reasoning::RuleId;

use super::super::rules::{OWL, OWL_RULES, PREFIXES, apply_rules};
use super::super::same_as::Equality;
use super::super::scheduling::Schedule;
use super::super::shared::CompiledRule;
use super::*;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";

/// Counts rows the joins decode, and can keep its destination unread.
#[derive(Default)]
struct Measured {
    data: GeneralizedDataset,
    write_only: bool,
    rows: Cell<usize>,
}

impl Graph for Measured {
    fn quads<'a>(
        &'a self,
        subject: Option<TermRef<'_>>,
        predicate: Option<TermRef<'_>>,
        object: Option<TermRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a> {
        self.data
            .quads_for_pattern(subject, predicate, object, Some(GraphNameRef::DefaultGraph))
            .map(|quad| {
                self.rows.set(self.rows.get() + 1);
                Ok(quad.into_owned())
            })
    }

    fn query(&self, query: PreparedSparqlQuery) -> Result<QueryResults<'_>> {
        Ok(query.on_queryable_dataset(&self.data).execute()?)
    }

    fn inference_heads(
        &self,
        query: PreparedSparqlQuery,
    ) -> Result<oxigraph::sparql::QueryTripleIter<'_, GeneralizedTriple>> {
        Ok(query
            .on_queryable_dataset(&self.data)
            .execute_inference_construct()?)
    }

    fn insert(&mut self, quad: GeneralizedQuad) -> Result<()> {
        if !self.write_only {
            self.data.insert(quad.as_ref());
        }
        Ok(())
    }

    fn withdraw(&mut self, _: GeneralizedQuadRef<'_>) -> Result<()> {
        panic!("rounds withdraw nothing")
    }

    fn cleanup_blank_predicates(&mut self) -> Result<()> {
        panic!("rounds do not postprocess storage")
    }
}

fn iri(value: &str) -> Term {
    NamedNode::new_unchecked(format!("urn:{value}")).into()
}

fn vocabulary(prefix: &str, name: &str) -> Term {
    NamedNode::new_unchecked(format!("{prefix}{name}")).into()
}

fn quad(subject: Term, predicate: Term, object: Term) -> GeneralizedQuad {
    GeneralizedQuad::new(subject, predicate, object, GraphName::DefaultGraph)
}

fn pending(quads: impl IntoIterator<Item = GeneralizedQuad>) -> Pending {
    let mut pending = Pending::default();
    for quad in quads {
        pending.insert(quad);
    }
    pending
}

fn equality_queries() -> Vec<PreparedSparqlQuery> {
    // bounded: the fixed equality table.
    OWL_RULES[..2]
        .iter()
        .map(|(head, body)| {
            SparqlEvaluator::new()
                .parse_query(&format!(
                    "{PREFIXES} CONSTRUCT {{ {head} }} WHERE {{ {body} }}"
                ))
                .unwrap()
        })
        .collect()
}

/// A deterministic generator, so a failure names a reproducible graph.
struct Sequence(u64);
impl Sequence {
    fn next(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % limit
    }
}

/// Dense small graphs over every predicate the flat catalogue reads.
fn random_graph(sequence: &mut Sequence, size: usize) -> Vec<GeneralizedQuad> {
    let nodes = [
        iri("a"),
        iri("b"),
        iri("c"),
        iri("p"),
        iri("q"),
        BlankNode::new_unchecked("n").into(),
        oxigraph::model::Literal::from("text").into(),
        oxigraph::model::Literal::from(1).into(),
        vocabulary(OWL, "Thing"),
        vocabulary(OWL, "TransitiveProperty"),
        vocabulary(OWL, "SymmetricProperty"),
        vocabulary(OWL, "FunctionalProperty"),
        vocabulary(OWL, "InverseFunctionalProperty"),
        vocabulary(OWL, "Class"),
        vocabulary(OWL, "ObjectProperty"),
    ];
    let predicates = [
        iri("p"),
        iri("q"),
        iri("p"),
        iri("q"),
        vocabulary(RDF, "type"),
        vocabulary(RDF, "type"),
        vocabulary(RDFS, "subClassOf"),
        vocabulary(RDFS, "subPropertyOf"),
        vocabulary(RDFS, "domain"),
        vocabulary(RDFS, "range"),
        vocabulary(OWL, "sameAs"),
        vocabulary(OWL, "equivalentClass"),
        vocabulary(OWL, "equivalentProperty"),
        vocabulary(OWL, "inverseOf"),
        vocabulary(OWL, "onProperty"),
        vocabulary(OWL, "someValuesFrom"),
        vocabulary(OWL, "allValuesFrom"),
        vocabulary(OWL, "hasValue"),
    ];
    (0..size)
        .map(|_| {
            quad(
                nodes[sequence.next(6)].clone(),
                predicates[sequence.next(predicates.len())].clone(),
                nodes[sequence.next(nodes.len())].clone(),
            )
        })
        .collect()
}

#[test]
fn every_round_matches_complete_evaluation_on_generated_graphs() {
    let equality_queries = equality_queries();
    let mut rounds = 0;
    for seed in 0..12 {
        let mut sequence = Sequence(seed);
        for mode in ["rdfs", "owlrl", "both"] {
            let queries = CompiledRule::for_mode(mode).unwrap();
            let equality = Equality::try_new().unwrap();
            let mut schedule = Schedule::for_mode(mode).unwrap();
            let mut data = Measured::default();
            for quad in random_graph(&mut sequence, 14) {
                data.data.insert(quad.as_ref());
            }
            for round in 0.. {
                assert!(round < 40, "seed {seed} {mode} does not converge");
                let mut expected = Pending::default();
                apply_rules(&data, &queries, &mut expected, true).unwrap();
                apply_rules(&data, &equality_queries, &mut expected, false).unwrap();

                let mut actual = Pending::default();
                let added = schedule.added(&data).unwrap();
                equality.apply(&data, added.as_ref(), &mut actual).unwrap();
                schedule.apply(&data, added.as_ref(), &mut actual).unwrap();
                if added.is_none() {
                    apply_rules(&data, &equality_queries, &mut actual, false).unwrap();
                }
                drop(added);
                assert_eq!(actual, expected, "seed {seed} {mode} round {round}");

                // Statements from outside the catalogue arrive in later rounds.
                let external: Vec<_> = random_graph(&mut sequence, 3)
                    .into_iter()
                    .filter(|quad| round < 4 && !data.data.contains(quad.as_ref()))
                    .collect();
                if actual.is_empty() && external.is_empty() {
                    break;
                }
                for quad in external {
                    actual.insert(quad);
                }
                schedule.publish(&mut data, actual).unwrap();
                rounds += 1;
            }
        }
    }
    assert!(rounds > 100, "generated graphs must exercise later rounds");
}

#[test]
fn a_round_reads_only_what_its_additions_join() {
    let rule = RuleId::Rdfs9.definition();
    let rule = DeltaRule::try_new(&[rule.head.as_atom().unwrap()], &rule.body).unwrap();
    let mut data = Measured::default();
    let (kind, broader) = (vocabulary(RDF, "type"), vocabulary(RDFS, "subClassOf"));
    data.data
        .insert(quad(iri("C"), broader.clone(), iri("D")).as_ref());
    for index in 0..1000 {
        data.data
            .insert(quad(iri(&format!("old{index}")), kind.clone(), iri("C")).as_ref());
    }
    let new = quad(iri("new"), kind.clone(), iri("C"));
    data.data.insert(new.as_ref());
    // Another predicate's additions and an unmatched class cost no rows either.
    let additions = pending([new, quad(iri("x"), iri("p"), iri("y"))]).into_additions();
    let added = AddedStatements::new(&data, &additions).unwrap();
    data.rows.set(0);
    let mut concluded = Pending::default();
    rule.apply(&data, &added, &mut concluded).unwrap();
    assert_eq!(concluded, pending([quad(iri("new"), kind, iri("D"))]));
    assert!(data.rows.get() <= 2, "{} rows read", data.rows.get());
}

#[test]
fn statements_the_graph_does_not_read_are_not_premises() {
    let mut data = Measured {
        write_only: true,
        ..Measured::default()
    };
    let kind = vocabulary(RDF, "type");
    data.data
        .insert(quad(iri("C"), vocabulary(RDFS, "subClassOf"), iri("D")).as_ref());
    let mut schedule = Schedule::for_mode("rdfs").unwrap();
    schedule
        .publish(&mut data, pending([quad(iri("s"), kind, iri("C"))]))
        .unwrap();
    let added = schedule.added(&data).unwrap();
    let mut concluded = Pending::default();
    schedule
        .apply(&data, added.as_ref(), &mut concluded)
        .unwrap();
    assert!(concluded.is_empty());
}

#[test]
fn unsupported_rule_shapes_are_refused() {
    use datalog_structural_model::VariableSymbol;
    let rule = RuleId::Rdfs9.definition();
    let head = rule.head.as_atom().unwrap();

    let mut short = head.clone();
    short.terms.pop();
    assert!(DeltaRule::try_new(&[&short], &rule.body).is_err());

    let mut unbound = head.clone();
    unbound.terms[0] = RuleTerm::Variable(VariableSymbol::new("unbound"));
    let unsafe_rule = DeltaRule::try_new(&[&unbound], &rule.body).unwrap();
    let mut data = Measured::default();
    let statements = [
        quad(iri("s"), vocabulary(RDF, "type"), iri("C")),
        quad(iri("C"), vocabulary(RDFS, "subClassOf"), iri("D")),
    ];
    for quad in &statements {
        data.data.insert(quad.as_ref());
    }
    let additions = pending(statements).into_additions();
    let added = AddedStatements::new(&data, &additions).unwrap();
    assert!(
        unsafe_rule
            .apply(&data, &added, &mut Pending::default())
            .is_err()
    );

    let Literal::Positive(atom) = &rule.body[0] else {
        panic!("flat body")
    };
    let negated = vec![Literal::Negative(atom.clone())];
    assert!(DeltaRule::try_new(&[head], &negated).is_err());

    let many: Vec<_> = (0..4)
        .map(|index| {
            let mut atom = atom.clone();
            for (position, term) in atom.terms.iter_mut().enumerate() {
                *term = RuleTerm::Variable(VariableSymbol::new(format!("v{index}_{position}")));
            }
            Literal::Positive(atom)
        })
        .collect();
    assert!(DeltaRule::try_new(&[head], &many).is_err());
}
