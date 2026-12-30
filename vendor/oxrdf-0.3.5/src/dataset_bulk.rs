//! One bulk build of the six indexes for a batch of new facts.
//!
//! Inserting fact by fact searches and rebalances six B-trees per fact. A bulk
//! insertion encodes every fact first, then sorts each index's keys once and
//! merges them with `BTreeSet::append`, which builds the trees from sorted runs.
use super::{Dataset, indexes::*};
use crate::QuadRef;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Pending facts for one [`Dataset`]. The indexes are merged when this guard
/// drops, so the dataset is never observable with unindexed interned facts.
pub struct BulkInsert<'a> {
    dataset: &'a mut Dataset,
    records: Vec<QuadRecord>,
}

impl Dataset {
    /// Start a bulk insertion; facts become visible when the guard drops.
    pub fn bulk_insert(&mut self) -> BulkInsert<'_> {
        BulkInsert {
            dataset: self,
            records: Vec::new(),
        }
    }
}

impl BulkInsert<'_> {
    /// Encode one fact; duplicates and existing facts are discarded on merge.
    pub fn insert<'b>(&mut self, quad: impl Into<QuadRef<'b>>) {
        let quad = self.dataset.encode_quad(quad.into());
        self.records.push(QuadRecord::from_spog(quad));
    }
}

fn merge<K: Ord>(index: &mut BTreeSet<K>, records: &[Arc<QuadRecord>], key: fn(Arc<QuadRecord>) -> K) {
    let mut keys: Vec<K> = records.iter().cloned().map(key).collect();
    keys.sort_unstable();
    let mut sorted: BTreeSet<K> = keys.into_iter().collect();
    index.append(&mut sorted);
}

impl Drop for BulkInsert<'_> {
    fn drop(&mut self) {
        let mut records = std::mem::take(&mut self.records);
        // QuadRecord orders as the GSPO index. A stable sort: of equal records, whose
        // language tags may be spelled differently, the first one stays.
        records.sort();
        records.dedup();
        let records: Vec<Arc<QuadRecord>> = records
            .into_iter()
            .filter(|record| !self.dataset.gspo.contains(record))
            .map(Arc::new)
            .collect();
        let dataset = &mut *self.dataset;
        merge(&mut dataset.gspo, &records, GspoKey::new);
        merge(&mut dataset.gpos, &records, GposKey::new);
        merge(&mut dataset.gosp, &records, GospKey::new);
        merge(&mut dataset.spog, &records, SpogKey::new);
        merge(&mut dataset.posg, &records, PosgKey::new);
        merge(&mut dataset.ospg, &records, OspgKey::new);
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn quad(s: &str, p: &str, o: &str) -> Quad {
        Quad::new(
            NamedNode::new_unchecked(s),
            NamedNode::new_unchecked(p),
            Literal::new_simple_literal(o),
            GraphName::DefaultGraph,
        )
    }

    #[test]
    fn the_first_spelling_of_a_language_tag_stays_in_every_index() {
        let tagged = |subject: &str, tag: &str| {
            Quad::new(
                NamedNode::new_unchecked(subject),
                NamedNode::new_unchecked("urn:p"),
                Literal::new_language_tagged_literal_unchecked("x", tag),
                GraphName::DefaultGraph,
            )
        };
        // Enough facts that an unstable sort would mix equal ones.
        let subjects: Vec<_> = (0..50).map(|index| format!("urn:{index}")).collect();
        let mut dataset = Dataset::new();
        dataset.insert(&tagged("urn:0", "EN-GB"));
        {
            let mut insert = dataset.bulk_insert();
            for tag in ["en-GB", "en-gb", "EN-gb"] {
                for subject in &subjects {
                    insert.insert(&tagged(subject, tag));
                }
            }
        }
        assert!(!dataset.insert(&tagged("urn:1", "EN-GB")));
        assert_eq!(dataset.len(), 50);
        for subject in &subjects {
            let first = if subject == "urn:0" { "EN-GB" } else { "en-GB" };
            let known = tagged(subject, "en-gb");
            let spelled = |quad: QuadRef<'_>| quad.object.to_string() == format!("\"x\"@{first}");
            assert!(dataset.quads_for_subject(&known.subject).all(spelled));
            assert!(
                dataset
                    .quads_for_object(&known.object)
                    .chain(dataset.quads_for_predicate(&known.predicate))
                    .chain(dataset.iter())
                    .filter(|quad| quad.subject == known.subject.as_ref())
                    .all(spelled)
            );
        }
        // A fact can come back in another spelling.
        dataset.remove(&tagged("urn:1", "en-gb"));
        dataset.insert(&tagged("urn:1", "en-gb"));
        let known = tagged("urn:1", "en-GB");
        assert_eq!(
            dataset
                .quads_for_subject(&known.subject)
                .map(|quad| quad.object.to_string())
                .collect::<Vec<_>>(),
            ["\"x\"@en-gb"]
        );
    }

    #[test]
    fn bulk_insert_equals_sequential_insertion() {
        let existing = [quad("urn:a", "urn:p", "1"), quad("urn:b", "urn:p", "2")];
        let added = [
            quad("urn:c", "urn:q", "3"),
            quad("urn:a", "urn:p", "1"),
            quad("urn:c", "urn:q", "3"),
            quad("urn:a", "urn:q", "2"),
        ];
        let mut sequential = Dataset::new();
        let mut bulk = Dataset::new();
        for q in &existing {
            sequential.insert(q);
            bulk.insert(q);
        }
        for q in &added {
            sequential.insert(q);
        }
        {
            let mut insert = bulk.bulk_insert();
            for q in &added {
                insert.insert(q);
            }
        }
        assert_eq!(bulk.len(), 4);
        assert_eq!(bulk, sequential);
        let p = NamedNodeRef::new_unchecked("urn:q");
        assert_eq!(
            bulk.quads_for_predicate(p).count(),
            sequential.quads_for_predicate(p).count()
        );
        let o = Literal::new_simple_literal("2");
        assert_eq!(bulk.quads_for_object(o.as_ref()).count(), 2);
        let s = NamedNodeRef::new_unchecked("urn:a");
        assert_eq!(bulk.quads_for_subject(s).count(), 2);
    }
}
