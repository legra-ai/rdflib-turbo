//! The names that the sides of nested and consecutive `MINUS` use.
//!
//! Every `MINUS` needs the names of all that is on its left and right. Collecting them anew each
//! time would take the square of the number of `MINUS`, so one hands them to the one around it.
use oxrdf::Variable;
use sparopt::algebra::GraphPattern;
use std::cell::Cell;
use std::ptr;

pub(crate) struct UsedNames {
    /// The pattern that uses them. This is only compared, never read.
    pattern: *const GraphPattern,
    /// For each column of a row whether the pattern uses its name.
    columns: Vec<bool>, // bounded: the variables of one query.
}

impl UsedNames {
    /// The names in `pattern`, of which `column` gives the column.
    pub(crate) fn of(pattern: &GraphPattern, mut column: impl FnMut(&Variable) -> usize) -> Self {
        let mut columns = Vec::with_capacity(16);
        pattern.lookup_used_variables(&mut |name| {
            let column = column(name);
            if columns.len() <= column {
                columns.resize(column + 1, false);
            }
            columns[column] = true;
        });
        Self { pattern, columns }
    }

    /// The names in `last`, if they are those of `pattern`.
    pub(crate) fn take(last: &Cell<Option<Self>>, pattern: &GraphPattern) -> Option<Self> {
        last.take().filter(|names| ptr::eq(names.pattern, pattern))
    }

    /// The columns that both use.
    pub(crate) fn shared_with(&self, other: &Self) -> impl Iterator<Item = usize> {
        self.columns
            .iter()
            .zip(&other.columns)
            .enumerate()
            .filter(|(_, (own, other))| **own && **other)
            .map(|(column, _)| column)
    }

    /// The names of `pattern`, which consists of the patterns of `self` and `other`.
    pub(crate) fn with(self, other: Self, pattern: &GraphPattern) -> Self {
        let (mut columns, few) = if self.columns.len() < other.columns.len() {
            (other.columns, self.columns)
        } else {
            (self.columns, other.columns)
        };
        for (column, used) in columns.iter_mut().zip(few) {
            *column |= used;
        }
        Self { pattern, columns }
    }
}
