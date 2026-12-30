//! Optional finite reference axioms, initialized before the first inference round.

use std::collections::BTreeSet;

#[cfg(all(test, feature = "allocation-profiling"))]
use crate::allocation_tests::trace;
use oxigraph::model::*;
use turbo_rdf_io::{DocumentParser, RdfSyntax};

use super::backend::Graph;
use super::publication::{InferenceOutput, Publication};
use super::{InferenceOutcome, InferenceRequest, expand_inner};
use crate::graph::{RDF, RDFS, XSD, iri};
use crate::{Error, Result};

#[derive(Clone, Copy, Default)]
pub(crate) struct InferenceOptions {
    pub axiomatic_triples: bool,
    pub datatype_axioms: bool,
    pub(crate) rdfs_literal_rules: RdfsLiteralRules,
    pub(crate) output: InferenceOutput,
}

/// The "hidden" literal sameAs rules in owlrl's `RDFS_Semantics.one_time_rules`.
///
/// owlrl 7.6.2 republishes every literal-object statement in the destination
/// and copies it to each literal whose Python value is equal (so `0`, `false`
/// and `0.0` merge). pySHACL 0.40.2 pre-inference uses `CustomRDFSSemantics`,
/// which overrides `one_time_rules` with a no-op; its `both` mode keeps the
/// combined closure's own one-time rules, which do not include these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RdfsLiteralRules {
    /// owlrl `RDFS_Semantics`: publish the literal identity rules.
    #[default]
    Published,
    /// pySHACL `CustomRDFSSemantics`: omit them.
    Omitted,
}

impl InferenceOptions {
    /// The options a caller selects by name through the Python API.
    pub(crate) fn requested(
        axiomatic_triples: bool,
        datatype_axioms: bool,
        output: &str,
    ) -> Result<Self> {
        Ok(Self {
            axiomatic_triples,
            datatype_axioms,
            output: InferenceOutput::parse(output)?,
            ..Self::default()
        })
    }

    /// pySHACL 0.40.2 pre-inference: `CustomRDFSSemantics` for `rdfs`, without axioms.
    pub(crate) fn pyshacl_pre_inference() -> Self {
        // pySHACL validates its reference closure, generalized statements included,
        // whatever the public default output becomes.
        Self {
            rdfs_literal_rules: RdfsLiteralRules::Omitted,
            output: InferenceOutput::Generalized,
            ..Self::default()
        }
    }
}

impl RdfsLiteralRules {
    pub(crate) fn published(self) -> bool {
        self == Self::Published
    }
}

/// Datatypes that are missing from OWL-RL 7.6.2's `RDFS_D_Axiomatic_Triples_types`,
/// where two other names stand twice (ADR 0095).
const UNLISTED_DATATYPES: [&str; 2] = ["nonNegativeInteger", "negativeInteger"];

/// The membership properties rdf:_1, rdf:_2, ... that the RDFS axioms describe.
///
/// RDF Semantics has axioms for all of them, and allows leaving out those that the
/// graph doesn't use. OWL-RL 7.6.2 documents "Maximal index of rdf:_i occurrence in
/// the graph", but counts triples and stops at a gap (ADR 0095).
enum ContainerMembership {
    /// rdf:_1 up to the largest number in the graph.
    Through(u64),
    // bounded: at most one name for each predicate of the caller's graph.
    Used(BTreeSet<NamedNode>),
}

impl ContainerMembership {
    /// One statement can name any rdf:_n. Beyond this number only the properties
    /// that occur are described.
    const CONTIGUOUS_LIMIT: u64 = 100_000;

    fn scan(data: &impl Graph) -> Result<Self> {
        let mut largest = 0;
        for quad in data.quads(None, None, None) {
            largest = largest.max(Self::index(&quad?.predicate).unwrap_or(0));
            if largest > Self::CONTIGUOUS_LIMIT {
                return Self::used(data);
            }
        }
        Ok(Self::Through(largest))
    }

    fn used(data: &impl Graph) -> Result<Self> {
        let mut used = BTreeSet::new();
        for quad in data.quads(None, None, None) {
            let predicate = quad?.predicate;
            if Self::index(&predicate).is_some()
                && let Term::NamedNode(property) = predicate
            {
                used.insert(property);
            }
        }
        Ok(Self::Used(used))
    }

    /// The n of rdf:_n, for a canonical positive decimal number.
    fn index(predicate: &Term) -> Option<u64> {
        let Term::NamedNode(node) = predicate else {
            return None;
        };
        let digits = node.as_str().strip_prefix(RDF)?.strip_prefix('_')?;
        if digits.is_empty()
            || digits.starts_with('0')
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        // A number beyond u64 is beyond the limit as well.
        Some(digits.parse().unwrap_or(u64::MAX))
    }

    fn describe(&self, mut insert: impl FnMut(Quad) -> Result<()>) -> Result<()> {
        let mut describe_one = |property: NamedNode| -> Result<()> {
            for (predicate, object) in [
                (iri(RDF, "type"), iri(RDF, "Property")),
                (iri(RDFS, "domain"), iri(RDFS, "Resource")),
                (iri(RDFS, "range"), iri(RDFS, "Resource")),
                (iri(RDF, "type"), iri(RDFS, "ContainerMembershipProperty")),
            ] {
                insert(Quad::new(
                    property.clone(),
                    predicate,
                    object,
                    GraphName::DefaultGraph,
                ))?;
            }
            Ok(())
        };
        match self {
            Self::Through(largest) => {
                (1..=*largest).try_for_each(|index| describe_one(iri(RDF, &format!("_{index}"))))
            }
            Self::Used(used) => used.iter().cloned().try_for_each(describe_one),
        }
    }
}

pub(super) struct PreparedOptions<'a> {
    mode: &'a str,
    options: InferenceOptions,
    containers: ContainerMembership,
}

impl<'a> PreparedOptions<'a> {
    pub(super) fn new(data: &impl Graph, mode: &'a str, options: InferenceOptions) -> Result<Self> {
        let containers = if options.axiomatic_triples && mode != "owlrl" {
            ContainerMembership::scan(data)?
        } else {
            ContainerMembership::Through(0)
        };
        Ok(Self {
            mode,
            options,
            containers,
        })
    }

    pub(super) fn insert(&self, mut insert: impl FnMut(Quad) -> Result<()>) -> Result<()> {
        for (enabled, rdfs, owl) in [
            (
                self.options.axiomatic_triples,
                include_str!("../../vendor/owlrl-7.6.2-axioms/RDFS_Axiomatic_Triples.nt"),
                include_str!("../../vendor/owlrl-7.6.2-axioms/OWLRL_Axiomatic_Triples.nt"),
            ),
            (
                self.options.datatype_axioms,
                include_str!("../../vendor/owlrl-7.6.2-axioms/RDFS_D_Axiomatic_Triples.nt"),
                include_str!("../../vendor/owlrl-7.6.2-axioms/OWLRL_D_Axiomatic_Triples.nt"),
            ),
        ] {
            if !enabled {
                continue;
            }
            for (selected, table) in [(self.mode != "owlrl", rdfs), (self.mode != "rdfs", owl)] {
                if selected {
                    DocumentParser::new(RdfSyntax::NTriples)
                        .parse(table, |quad| insert(quad.into_owned()))?;
                }
            }
        }
        if self.options.datatype_axioms {
            for name in UNLISTED_DATATYPES {
                insert(Quad::new(
                    iri(XSD, name),
                    iri(RDF, "type"),
                    iri(RDFS, "Datatype"),
                    GraphName::DefaultGraph,
                ))?;
            }
        }
        self.containers.describe(insert)
    }
}

/// Run one closure and publish the selected statements in its destination.
pub(super) fn expand_configured<'a>(
    data: &mut impl Graph,
    mode: &'a str,
    request: InferenceRequest,
) -> Result<(PreparedOptions<'a>, InferenceOutcome)> {
    let mut publication = Publication::new(data, request.options.output);
    let expanded = expand_generalized(&mut publication, mode, request)?;
    publication.finish()?;
    Ok(expanded)
}

fn expand_generalized<'a>(
    data: &mut impl Graph,
    mode: &'a str,
    request: InferenceRequest,
) -> Result<(PreparedOptions<'a>, InferenceOutcome)> {
    #[cfg(all(test, feature = "allocation-profiling"))]
    trace::mark("configured_enter", 0, (0, 0));
    if mode == super::standard_numeric::MODE {
        if request.options.axiomatic_triples || request.options.datatype_axioms {
            return Err(Error::Unsupported(
                "Standard numeric core excludes optional axioms".into(),
            ));
        }
        let prepared = PreparedOptions::new(data, mode, InferenceOptions::default())?;
        let outcome = super::standard_numeric::expand(data, request)?;
        return Ok((prepared, outcome));
    }
    match mode {
        "none" | "" => {
            return Ok((
                PreparedOptions::new(data, mode, InferenceOptions::default())?,
                InferenceOutcome::default(),
            ));
        }
        "rdfs" | "owlrl" | "both" => {}
        _ => return Err(Error::Unsupported(format!("inference: {mode}"))),
    }
    let prepared = PreparedOptions::new(data, mode, request.options)?;
    if mode != "owlrl" && request.options.datatype_axioms {
        // Original RDFS add_d_axioms directly publishes each input object's
        // explicit datatype before adding the finite schema table. Retain only
        // actual destination-absent output, never a copy of the input relation.
        let mut additions = super::Pending::default();
        for quad in data.quads(None, None, None) {
            let quad = quad?;
            if let Term::Literal(literal) = &quad.object
                && literal.language_tag().is_none()
                && literal.has_explicit_datatype()
            {
                let typing = GeneralizedQuad::new(
                    quad.object.clone(),
                    iri(RDF, "type"),
                    literal.datatype(),
                    GraphName::DefaultGraph,
                );
                if !data.contains_destination(typing.as_ref())? {
                    additions.insert(typing);
                }
            }
        }
        for quad in additions.into_heads() {
            data.insert_head(quad)?;
        }
    }
    prepared.insert(|quad| data.insert(quad.into()))?;
    #[cfg(all(test, feature = "allocation-profiling"))]
    trace::mark("configured_initialization_done", 0, (0, 0));
    let outcome = expand_inner(data, mode, request)?;
    #[cfg(all(test, feature = "allocation-profiling"))]
    trace::mark("configured_return", 0, (0, 0));
    Ok((prepared, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxrdf::GeneralizedDataset;

    #[test]
    fn container_axioms_are_contiguous_up_to_exactly_the_limit() {
        for (largest, through, described) in [
            (99_999, Some(99_999), 99_999),
            (100_000, Some(100_000), 100_000),
            (100_001, None, 2),
        ] {
            let mut data: GeneralizedDataset = [2, largest]
                .into_iter()
                .map(|index: u64| {
                    GeneralizedQuad::new(
                        iri("urn:", "subject"),
                        iri(RDF, &format!("_{index}")),
                        iri("urn:", "object"),
                        GraphName::DefaultGraph,
                    )
                })
                .collect();
            let scanned = ContainerMembership::scan(&data.transaction()).unwrap();
            let number = match &scanned {
                ContainerMembership::Through(number) => Some(*number),
                ContainerMembership::Used(_) => None,
            };
            assert_eq!(number, through, "{largest}");
            let mut axioms = 0;
            scanned
                .describe(|_| {
                    axioms += 1;
                    Ok(())
                })
                .unwrap();
            assert_eq!(axioms, described * 4, "{largest}");
        }
    }

    #[test]
    fn pyshacl_pre_inference_publishes_the_generalized_closure() {
        assert_eq!(
            InferenceOptions::pyshacl_pre_inference().output,
            InferenceOutput::Generalized
        );
    }

    #[test]
    fn pyshacl_pre_inference_omits_the_rdfs_literal_identity_rules() {
        // owlrl's RDFS one-time rules republish each literal-object statement in the
        // destination and copy it to every literal of equal Python value (0 == false).
        // pySHACL's CustomRDFSSemantics replaces them with a no-op.
        let zero = Literal::new_typed_literal("0", iri(XSD, "integer"));
        let falsity = Literal::new_typed_literal("false", iri(XSD, "boolean"));
        let statement = |object: &Literal, graph: GraphName| {
            GeneralizedQuad::new(iri("urn:", "a"), iri("urn:", "p"), object.clone(), graph)
        };
        let unrelated = GeneralizedQuad::new(
            iri("urn:", "b"),
            iri("urn:", "q"),
            falsity.clone(),
            GraphName::DefaultGraph,
        );
        let destination = GraphName::from(iri("urn:", "inference"));
        for (options, published) in [
            (InferenceOptions::default(), true),
            (InferenceOptions::pyshacl_pre_inference(), false),
        ] {
            let mut data = GeneralizedDataset::from_iter([
                statement(&zero, GraphName::DefaultGraph),
                unrelated.clone(),
            ]);
            super::super::expand_into(&mut data, "rdfs", destination.clone(), options.into())
                .unwrap();
            assert_eq!(
                data.contains(&statement(&zero, destination.clone())),
                published
            );
            assert_eq!(
                data.contains(&statement(&falsity, destination.clone())),
                published
            );
            assert!(!data.contains(&statement(&falsity, GraphName::DefaultGraph)));
        }
    }

    #[test]
    fn rdfs_datatype_axioms_type_input_literals_in_the_requested_destination() {
        for datatype_axioms in [false, true] {
            let value = Literal::new_typed_literal("7", iri(XSD, "integer"));
            let input = GeneralizedQuad::new(
                iri("urn:", "s"),
                iri("urn:", "p"),
                value.clone(),
                GraphName::DefaultGraph,
            );
            let mut data = GeneralizedDataset::from_iter([input.clone()]);
            let request = InferenceRequest {
                options: InferenceOptions {
                    datatype_axioms,
                    axiomatic_triples: false,
                    ..Default::default()
                },
                ..InferenceRequest::default()
            };
            super::super::expand(&mut data, "rdfs", request).unwrap();
            for kind in ["integer", "decimal"] {
                assert_eq!(
                    data.contains(&GeneralizedQuad::new(
                        value.clone(),
                        iri(RDF, "type"),
                        iri(XSD, kind),
                        GraphName::DefaultGraph
                    )),
                    datatype_axioms,
                    "{kind}"
                );
            }
            let store = oxigraph::store::Store::new().unwrap();
            store.insert_generalized(&input).unwrap();
            let destination = GraphName::from(iri("urn:", "destination"));
            let request = InferenceRequest {
                options: InferenceOptions {
                    datatype_axioms,
                    axiomatic_triples: false,
                    ..Default::default()
                },
                ..InferenceRequest::default()
            };
            let mut transaction = store.start_transaction().unwrap();
            super::super::scoped::expand(
                &mut transaction,
                "rdfs",
                Some(GraphName::DefaultGraph),
                destination.clone(),
                request,
            )
            .unwrap();
            for kind in ["integer", "decimal"] {
                assert_eq!(
                    transaction
                        .contains_generalized(&GeneralizedQuad::new(
                            value.clone(),
                            iri(RDF, "type"),
                            iri(XSD, kind),
                            destination.clone()
                        ))
                        .unwrap(),
                    datatype_axioms && kind == "integer",
                    "destination {kind}"
                );
                assert!(
                    !transaction
                        .contains_generalized(&GeneralizedQuad::new(
                            value.clone(),
                            iri(RDF, "type"),
                            iri(XSD, kind),
                            GraphName::DefaultGraph
                        ))
                        .unwrap()
                );
            }
        }
    }
}
