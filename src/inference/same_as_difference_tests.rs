//! Existing-head probe budgets for immutable one-round equality composition.
use oxrdf::GeneralizedDataset;
use std::cell::Cell;

use oxigraph::model::*;
use oxigraph::sparql::{PreparedSparqlQuery, QueryResults};

use super::super::{Graph, Pending};
use super::rows::{Rows, SubjectRow};
use crate::Result;

struct ExistingHeads<'a> {
    data: &'a GeneralizedDataset,
    probes: Cell<usize>,
    work: Cell<usize>,
    incoming: Cell<usize>,
    full_scans: Cell<usize>,
}

impl<'data> Graph for ExistingHeads<'data> {
    fn quads<'a>(
        &'a self,
        s: Option<TermRef<'_>>,
        p: Option<TermRef<'_>>,
        o: Option<TermRef<'_>>,
    ) -> impl Iterator<Item = Result<GeneralizedQuad>> + use<'a, 'data> {
        self.work.set(self.work.get() + 1);
        if s.is_none() && o.is_none() {
            self.full_scans.set(self.full_scans.get() + 1);
        }
        if s.is_none() && o.is_some() {
            self.incoming.set(self.incoming.get() + 1);
        }
        self.data
            .quads_for_pattern(s, p, o, Some(GraphNameRef::DefaultGraph))
            .map(|quad| {
                self.work.set(self.work.get() + 1);
                Ok(quad.into_owned())
            })
    }

    fn contains(&self, quad: GeneralizedQuadRef<'_>) -> Result<bool> {
        let present = self.data.contains(quad);
        if present {
            self.probes.set(self.probes.get() + 1);
        }
        Ok(present)
    }

    fn query(&self, _: PreparedSparqlQuery) -> Result<QueryResults<'_>> {
        panic!("equality composition uses indexed source reads")
    }

    fn inference_heads(
        &self,
        _: PreparedSparqlQuery,
    ) -> Result<oxigraph::sparql::QueryTripleIter<'_, GeneralizedTriple>> {
        panic!("equality composition uses indexed source reads")
    }

    fn withdraw(&mut self, _: GeneralizedQuadRef<'_>) -> crate::Result<()> {
        panic!("generalized output withdraws nothing")
    }

    fn cleanup_blank_predicates(&mut self) -> Result<()> {
        panic!("immutable kernel fixture must not postprocess storage")
    }

    fn insert(&mut self, _: GeneralizedQuad) -> Result<()> {
        panic!("one round must not publish into its immutable source")
    }
}

fn node(index: usize) -> NamedNode {
    NamedNode::new(format!("urn:difference:{index}")).unwrap()
}

#[test]
fn indexed_test_graph_owns_temporary_pattern_filters() {
    let mut data = GeneralizedDataset::new();
    let quad = GeneralizedQuad::new(node(0), node(1), node(2), GraphName::DefaultGraph);
    data.insert(quad.as_ref());
    let reads = ExistingHeads {
        data: &data,
        probes: Cell::new(0),
        work: Cell::new(0),
        incoming: Cell::new(0),
        full_scans: Cell::new(0),
    };
    let mut scan = {
        let subject = node(0);
        let predicate = node(1);
        let object = node(2);
        reads.quads(
            Some(subject.as_ref().into()),
            Some(predicate.as_ref().into()),
            Some(object.as_ref().into()),
        )
    };
    assert_eq!(scan.next().unwrap().unwrap(), quad);
    assert!(scan.next().is_none());
}

#[test]
fn ring_composition_never_probes_already_present_heads() {
    let predicate = NamedNode::new("http://www.w3.org/2002/07/owl#sameAs").unwrap();
    for size in [64, 128] {
        let mut data = GeneralizedDataset::new();
        for index in 0..size {
            data.insert(
                GeneralizedQuad::new(
                    node(index),
                    predicate.clone(),
                    node((index + 1) % size),
                    GraphName::DefaultGraph,
                )
                .as_ref(),
            );
        }
        // bounded: these rings have at most128 nodes and128² closure facts.
        for round in 0..16 {
            let reads = ExistingHeads {
                data: &data,
                probes: Cell::new(0),
                work: Cell::new(0),
                incoming: Cell::new(0),
                full_scans: Cell::new(0),
            };
            let mut pending = Pending::default();
            let mut rows = Rows::new(&reads, &predicate, &mut pending).unwrap();
            reads.probes.set(0);
            rows.extend(&reads, &predicate, &mut pending).unwrap();
            assert_eq!(
                reads.probes.get(),
                0,
                "size={size} round={round} probed existing equality heads"
            );
            if pending.is_empty() {
                assert_eq!(data.len(), size * size);
                break;
            }
            assert!(round < 15);
            for quad in pending {
                assert!(!data.contains(&quad));
                data.insert(quad.as_ref());
            }
        }
    }
}

#[test]
fn irreflexive_ring_preparation_reuses_its_existing_outgoing_reads() {
    let predicate = NamedNode::new("http://www.w3.org/2002/07/owl#sameAs").unwrap();
    for size in [64, 128] {
        let data = GeneralizedDataset::from_iter((0..size).map(|index| {
            GeneralizedQuad::new(
                node(index),
                predicate.clone(),
                node((index + 1) % size),
                GraphName::DefaultGraph,
            )
        }));
        let reads = ExistingHeads {
            data: &data,
            probes: Cell::new(0),
            work: Cell::new(0),
            incoming: Cell::new(0),
            full_scans: Cell::new(0),
        };
        let mut pending = Pending::default();
        Rows::new(&reads, &predicate, &mut pending).unwrap();
        assert_eq!(pending.len(), size);
        // bounded: one source scan and one single-result outgoing read per node.
        assert_eq!(reads.work.get(), 1 + 3 * size, "ring size={size}");
        assert_eq!(reads.full_scans.get(), 1);
    }
}

#[test]
fn disjoint_closed_groups_do_not_repeat_incoming_row_reads() {
    let predicate = NamedNode::new("http://www.w3.org/2002/07/owl#sameAs").unwrap();
    const GROUPS: usize = 32;
    for size in [1, 2, 16] {
        let mut data = GeneralizedDataset::new();
        for group in 0..GROUPS {
            for left in 0..size {
                for right in 0..size {
                    data.insert(
                        GeneralizedQuad::new(
                            node(group * size + left),
                            predicate.clone(),
                            node(group * size + right),
                            GraphName::DefaultGraph,
                        )
                        .as_ref(),
                    );
                }
            }
        }
        let reads = ExistingHeads {
            data: &data,
            probes: Cell::new(0),
            work: Cell::new(0),
            incoming: Cell::new(0),
            full_scans: Cell::new(0),
        };
        let mut pending = Pending::default();
        let mut rows = Rows::new(&reads, &predicate, &mut pending).unwrap();
        assert_eq!(rows.groups.len(), GROUPS);
        assert_eq!(
            reads.probes.get(),
            0,
            "closed group size={size} redundantly probed existing reverse edges"
        );
        assert_eq!(
            reads.full_scans.get(),
            1,
            "row preparation added a source pass"
        );
        reads.work.set(0);
        reads.incoming.set(0);
        rows.extend(&reads, &predicate, &mut pending).unwrap();
        assert!(pending.is_empty());
        // bounded: one outgoing read and one representative row per exact group.
        let budget = GROUPS * (1 + size);
        assert_eq!(reads.work.get(), budget, "closed group size={size}");
        assert_eq!(reads.incoming.get(), 0, "closed group size={size}");
        assert_eq!(reads.full_scans.get(), 1, "composition added a source pass");
    }
}

#[test]
fn subject_row_annotation_retains_one_machine_word_and_exact_indices() {
    assert_eq!(
        std::mem::size_of::<SubjectRow>(),
        std::mem::size_of::<usize>()
    );
    assert_eq!(
        std::mem::align_of::<SubjectRow>(),
        std::mem::align_of::<usize>()
    );
    for index in [0, 1, 17, usize::MAX / 2] {
        let mut row = SubjectRow::new(index);
        assert_eq!(row.group(), index);
        assert!(!row.has_cross_group_incoming());
        row.mark_cross_group_incoming();
        row.mark_cross_group_incoming();
        assert_eq!(row.group(), index);
        assert!(row.has_cross_group_incoming());
    }
}

#[test]
#[should_panic(expected = "equality row index exceeds its subject slot")]
fn subject_row_index_overflow_fails_explicitly() {
    SubjectRow::new(usize::MAX);
}
