//! Rows in memory that other rows look up by the values they share.
use super::InternalTuple;
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[cfg(test)]
thread_local! {
    /// How many rows were compared with another one.
    pub(crate) static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The places of rows, by the hash of their values for some variables.
type Places = FxHashMap<u64, Vec<usize>>;

/// The rows that have a value for the same variables.
struct Shape {
    bound: Vec<usize>,
    places: Vec<usize>,
    // bounded: one for each set of variables that the other side of one join binds.
    by_shared: RefCell<FxHashMap<Vec<usize>, Rc<Places>>>,
}

/// Rows that stay as they are, in their order.
///
/// Rows without a value for some variables fit others than rows that have it. So rows are kept
/// apart by the variables that they bind, and each part has an index of its own.
pub(super) struct RowIndex<T> {
    rows: Vec<InternalTuple<T>>,
    shapes: Vec<Shape>,
}

fn key<T: Hash>(row: &InternalTuple<T>, shared: &[usize]) -> u64 {
    let mut hasher = FxHasher::default();
    for index in shared {
        row.get(*index).hash(&mut hasher);
    }
    hasher.finish()
}

impl<T: Clone + Hash> RowIndex<T> {
    pub(super) fn new(rows: Vec<InternalTuple<T>>) -> Self {
        let mut by_bound = FxHashMap::<Vec<usize>, Vec<usize>>::default();
        for (place, row) in rows.iter().enumerate() {
            let bound = row
                .iter()
                .enumerate()
                .filter_map(|(index, value)| value.map(|_| index))
                .collect();
            by_bound.entry(bound).or_default().push(place);
        }
        let shapes = by_bound
            .into_iter()
            .map(|(bound, places)| Shape {
                bound,
                places,
                by_shared: RefCell::default(),
            })
            .collect();
        Self { rows, shapes }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn row(&self, place: usize) -> &InternalTuple<T> {
        &self.rows[place]
    }

    /// The places of the rows that can fit another one, in order. A row that is left out has
    /// another value. The caller still compares, because a hash can be the same by chance.
    pub(super) fn candidates(&self, other: &InternalTuple<T>) -> Vec<usize> {
        let mut found = Vec::new(); // bounded: the rows that are in memory already.
        for shape in &self.shapes {
            let shared = (shape.bound.iter().copied())
                .filter(|index| other.contains(*index))
                .collect::<Vec<_>>();
            if shared.is_empty() {
                found.extend_from_slice(&shape.places);
                continue;
            }
            let hash = key(other, &shared);
            let places = Rc::clone(
                shape
                    .by_shared
                    .borrow_mut()
                    .entry(shared)
                    .or_insert_with_key(|shared| {
                        let mut places = Places::default();
                        for place in &shape.places {
                            places
                                .entry(key(&self.rows[*place], shared))
                                .or_default()
                                .push(*place);
                        }
                        Rc::new(places)
                    }),
            );
            found.extend(places.get(&hash).into_iter().flatten());
        }
        if self.shapes.len() > 1 {
            found.sort_unstable();
        }
        #[cfg(test)]
        COMPARED.with(|compared| compared.set(compared.get() + found.len()));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(values: &[Option<u32>]) -> InternalTuple<u32> {
        let mut row = InternalTuple::with_capacity(values.len());
        for (index, value) in values.iter().enumerate() {
            if let Some(value) = value {
                row.set(index, *value);
            }
        }
        row
    }

    #[test]
    fn a_row_is_compared_only_with_rows_that_share_its_values() {
        for count in [1_000, 2_000] {
            let rows = (0..count).map(|n| row(&[Some(n), None, Some(n / 2)]));
            let index = RowIndex::new(rows.collect());
            let compared = (0..count)
                .map(|n| index.candidates(&row(&[Some(n), Some(7)])).len())
                .sum::<usize>();
            assert_eq!(compared, index.len());
        }
    }

    #[test]
    fn candidates_are_all_rows_that_fit_in_their_order() {
        let values = [None, Some(1), Some(2)];
        let all = (0..3 * 27)
            .map(|n| row(&[values[n % 3], values[n / 3 % 3], values[n / 9 % 3]]))
            .collect::<Vec<_>>();
        let index = RowIndex::new(all.clone());
        for other in &all {
            let expected = (0..all.len())
                .filter(|place| all[*place].combine_with(other).is_some())
                .collect::<Vec<_>>();
            assert_eq!(index.candidates(other), expected);
        }
    }

    #[test]
    fn rows_without_a_shared_value_are_all_candidates() {
        let index = RowIndex::new(vec![row(&[Some(1)]), row(&[]), row(&[Some(1)])]);
        assert_eq!(index.candidates(&row(&[None, Some(5)])), [0, 1, 2]);
        assert_eq!(index.candidates(&row(&[Some(2)])), [1]);
    }
}
