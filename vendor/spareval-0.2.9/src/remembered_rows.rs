//! The rows that a subquery in a loop gave for each key, so that a key which comes again costs
//! no reads. The key is all that the subquery gets from the row outside.

use crate::error::QueryEvaluationError;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::hash::Hash;
use std::mem::size_of;
use std::rc::Rc;

/// The values of the variables that a subquery returns, in their order.
pub type Row<T> = Vec<Option<T>>;
type Rows<'a, T> = Box<dyn Iterator<Item = Result<Row<T>, QueryEvaluationError>> + 'a>;

/// So many different keys without one that came before: the next ones won't either.
const KEYS_WITHOUT_REPEAT: usize = 4096;

/// What all subqueries of one query remember together.
pub struct Budget {
    rows: Cell<usize>,
    bytes: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(100_000, 32 << 20)
    }
}

impl Budget {
    pub const fn new(rows: usize, bytes: usize) -> Self {
        Self {
            rows: Cell::new(rows),
            bytes: Cell::new(bytes),
        }
    }

    fn take(&self, rows: usize, bytes: usize) -> bool {
        let (Some(rows), Some(bytes)) = (
            self.rows.get().checked_sub(rows),
            self.bytes.get().checked_sub(bytes),
        ) else {
            return false;
        };
        self.rows.set(rows);
        self.bytes.set(bytes);
        true
    }

    fn give_back(&self, rows: usize, bytes: usize) {
        self.rows.set(self.rows.get() + rows);
        self.bytes.set(self.bytes.get() + bytes);
    }
}

/// The rows of one subquery.
// bounded: by the budget of the query.
pub struct RememberedRows<T> {
    budget: Rc<Budget>,
    by_key: RefCell<FxHashMap<Row<T>, Rc<[Row<T>]>>>,
    taken: Cell<(usize, usize)>,
    is_off: Cell<bool>,
    has_repeat: Cell<bool>,
}

impl<T: Clone + Eq + Hash> RememberedRows<T> {
    pub fn new(budget: Rc<Budget>) -> Self {
        Self {
            budget,
            by_key: RefCell::default(),
            taken: Cell::default(),
            is_off: Cell::new(false),
            has_repeat: Cell::new(false),
        }
    }

    /// The rows for a key: the remembered ones, or those that `evaluate` gives. These are
    /// remembered once the last one was read without an error. `text_size` is the memory that a
    /// value has besides `T`.
    pub fn rows<'a>(
        self: &Rc<Self>,
        key: Row<T>,
        evaluate: impl FnOnce(Row<T>) -> Rows<'a, T>,
        text_size: impl Fn(&Row<T>) -> usize + 'a,
    ) -> Rows<'a, T>
    where
        T: 'a,
    {
        if self.is_off.get() {
            return evaluate(key);
        }
        let known = self.by_key.borrow().get(&key).map(Rc::clone);
        if let Some(rows) = known {
            self.has_repeat.set(true);
            return Box::new((0..rows.len()).map(move |place| Ok(rows[place].clone())));
        }
        Box::new(Remembering {
            rows: evaluate(key.clone()),
            bytes: row_size(&key),
            unfinished: Some((key, Vec::new())),
            memory: Rc::clone(self),
            text_size,
        })
    }

    fn insert(&self, key: Row<T>, rows: Vec<Row<T>>, bytes: usize) {
        // A key without rows needs a place too.
        let count = rows.len() + 1;
        if self.is_off.get() || !self.budget.take(count, bytes) {
            return;
        }
        let (all_rows, all_bytes) = self.taken.get();
        self.taken.set((all_rows + count, all_bytes + bytes));
        let mut by_key = self.by_key.borrow_mut();
        if by_key.insert(key, rows.into()).is_some() {
            // Evaluated twice at the same time.
            self.budget.give_back(count, bytes);
            self.taken.set((all_rows, all_bytes));
        }
        if by_key.len() >= KEYS_WITHOUT_REPEAT && !self.has_repeat.get() {
            self.is_off.set(true);
            *by_key = FxHashMap::default();
            let (rows, bytes) = self.taken.take();
            self.budget.give_back(rows, bytes);
        }
    }
}

impl<T> Drop for RememberedRows<T> {
    fn drop(&mut self) {
        let (rows, bytes) = self.taken.get();
        self.budget.give_back(rows, bytes);
    }
}

fn row_size<T>(row: &Row<T>) -> usize {
    size_of::<Row<T>>() + row.capacity() * size_of::<Option<T>>()
}

struct Remembering<'a, T, S> {
    rows: Rows<'a, T>,
    bytes: usize,
    /// The key and its rows so far, or nothing if they can't be remembered.
    unfinished: Option<(Row<T>, Vec<Row<T>>)>,
    memory: Rc<RememberedRows<T>>,
    text_size: S,
}

impl<T: Clone + Eq + Hash, S: Fn(&Row<T>) -> usize> Iterator for Remembering<'_, T, S> {
    type Item = Result<Row<T>, QueryEvaluationError>;

    fn next(&mut self) -> Option<Self::Item> {
        let row = self.rows.next();
        match &row {
            Some(Ok(row)) => {
                if let Some((_, rows)) = &mut self.unfinished {
                    self.bytes += row_size(row) + (self.text_size)(row);
                    let budget = &self.memory.budget;
                    if rows.len() < budget.rows.get() && self.bytes <= budget.bytes.get() {
                        rows.push(row.clone());
                    } else {
                        self.unfinished = None;
                    }
                }
            }
            Some(Err(_)) => self.unfinished = None,
            None => {
                if let Some((key, rows)) = self.unfinished.take() {
                    self.memory.insert(key, rows, self.bytes);
                }
            }
        }
        row
    }
}

#[cfg(test)]
#[path = "remembered_rows_tests.rs"]
mod tests;
