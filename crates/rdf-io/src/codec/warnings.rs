//! What a document has that is not read, for the caller's log.

use std::fmt::Display;

/// Messages about one sort of thing that a document has and that is ignored.
pub(super) struct Warnings {
    /// The syntax and the sort, such as `JSON-LD term` and `JSON-LD terms`.
    one: &'static str,
    many: &'static str,
    // bounded: `Warnings::SHOWN` messages.
    shown: Vec<String>,
    total: u64,
}

impl Warnings {
    /// How many of one sort are named for one document.
    const SHOWN: usize = 5;

    pub(super) const fn new(one: &'static str, many: &'static str) -> Self {
        Self {
            one,
            many,
            shown: Vec::new(),
            total: 0,
        }
    }

    /// `text` is ignored, for this reason.
    pub(super) fn add(&mut self, text: &str, place: Option<impl Display>, reason: &str) {
        self.total += 1;
        if self.shown.len() == Self::SHOWN {
            return;
        }
        let place = place
            .map(|place| format!(" at {place}"))
            .unwrap_or_default();
        self.shown
            .push(format!("{} {text:?}{place} is ignored: {reason}", self.one));
    }

    /// There were so many, although not all were added.
    pub(super) const fn count(&mut self, total: u64) {
        self.total = total;
    }

    pub(super) fn finish(mut self) -> Vec<String> {
        let more = self.total - self.shown.len() as u64;
        if more > 0 {
            self.shown
                .push(format!("{more} more {} are ignored", self.many));
        }
        self.shown
    }
}
