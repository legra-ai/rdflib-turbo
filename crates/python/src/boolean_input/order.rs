//! The order in which an exact Memory graph's rows enter its copy (ADR 0091).
//!
//! The native store gives every quad its own allocation and finds rows by
//! following the quads that share a term, so rows inserted together are read
//! together. `Memory` keeps a context's rows in a Python set, whose hash order
//! scatters the rows of one subject. It also keeps its subjects in a
//! dictionary, in the order they were first added: a copy takes its rows
//! subject by subject in that order.
//!
//! The order is a hint: it moves rows and never adds, drops or changes one. It
//! follows no object address, so one program with one hash seed copies its rows
//! in one order.
use pyo3::prelude::*;
use pyo3::types::{PyDict, PySet, PyTuple, PyType};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// The place of each subject among the subjects of one copy.
pub(super) struct SubjectOrder<'py> {
    /// The exact IRI and blank-node classes: hashing them runs no user code.
    classes: [Bound<'py, PyType>; 2],
    // bounded: at most two entries per row of one copy, dropped before the
    // copy is built. Keyed by the string hash, which equal subjects share.
    places: HashMap<usize, usize, BuildHasherDefault<super::kept::AddressHasher>>,
}

impl<'py> SubjectOrder<'py> {
    /// `rows` subject by subject, in the order of `subjects`, the store's
    /// subject index. The rows of one subject keep their order.
    pub fn arrange(
        rows: &Bound<'py, PySet>,
        subjects: &Bound<'py, PyDict>,
        classes: &[Py<PyType>; 3],
    ) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let py = rows.py();
        let mut order = Self {
            classes: [classes[0].bind(py).clone(), classes[1].bind(py).clone()],
            places: HashMap::default(),
        };
        // A graph has no more subjects than rows. A larger index belongs to a
        // store shared with other graphs, which this copy does not pay for: its
        // subjects are then placed as its rows name them.
        if subjects.len() <= rows.len() {
            order.places.reserve(subjects.len());
            // The key list is a copy: no other thread can change it meanwhile.
            for subject in subjects.keys() {
                order.place(&subject)?;
            }
        }
        // bounded: a few words per row of one copy, dropped once it is built.
        let rows: Vec<_> = rows.iter().collect();
        let places = rows
            .iter()
            .map(|row| order.place(&row.cast::<PyTuple>()?.get_item(0)?))
            .collect::<PyResult<Vec<_>>>()?;
        Ok(order.sorted(rows, &places))
    }

    /// The place of one subject, the next free one if it is new. A foreign
    /// subject has none: its hash could run user code.
    fn place(&mut self, subject: &Bound<'py, PyAny>) -> PyResult<Option<usize>> {
        let kind = subject.get_type();
        if !self.classes.iter().any(|class| kind.is(class)) {
            return Ok(None);
        }
        let next = self.places.len();
        let hash = subject.hash()?.cast_unsigned();
        Ok(Some(*self.places.entry(hash).or_insert(next)))
    }

    /// A stable counting sort of `rows` by place; rows without one go last.
    fn sorted<T>(self, rows: Vec<T>, places: &[Option<usize>]) -> Vec<T> {
        let last = self.places.len();
        drop(self.places);
        let mut next = vec![0; last + 2];
        for place in places {
            next[place.unwrap_or(last) + 1] += 1;
        }
        for place in 1..next.len() {
            next[place] += next[place - 1];
        }
        let mut sorted: Vec<_> = std::iter::repeat_with(|| None).take(rows.len()).collect();
        for (row, place) in rows.into_iter().zip(places) {
            let slot = &mut next[place.unwrap_or(last)];
            sorted[*slot] = Some(row);
            *slot += 1;
        }
        sorted.into_iter().flatten().collect()
    }
}
