//! The RDF 1.2 base direction as the two words the Python boundary carries.
use oxigraph::model::BaseDirection;

use crate::{Error, Result};

/// A literal's base direction, spelled exactly as RDF 1.2 syntax writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Direction(BaseDirection);

impl Direction {
    /// Parses the `ltr` / `rtl` word of a Python `BaseDirection`.
    pub(crate) fn parse(word: &str) -> Result<Self> {
        match word {
            "ltr" => Ok(Self(BaseDirection::Ltr)),
            "rtl" => Ok(Self(BaseDirection::Rtl)),
            _ => Err(Error::Invalid(format!(
                "Base direction must be 'ltr' or 'rtl', not {word:?}"
            ))),
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self.0 {
            BaseDirection::Ltr => "ltr",
            BaseDirection::Rtl => "rtl",
        }
    }

    pub(crate) fn base(self) -> BaseDirection {
        self.0
    }
}

impl From<BaseDirection> for Direction {
    fn from(direction: BaseDirection) -> Self {
        Self(direction)
    }
}
