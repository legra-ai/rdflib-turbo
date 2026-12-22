//! Whether RDFLib converts an `rdf:HTML` lexical form to a value.
//!
//! RDFLib's `_parse_html` runs `html5rdf.HTMLParser(strict=True).parseFragment`
//! (context element `div`, scripting disabled) and keeps no value when any
//! parse error is raised. Strict mode stops at the first error, so only the
//! error-free paths of html5rdf's tokenizer need reproducing:
//! [`tokenizer`] and [`tree`] port them from html5rdf 1.2.1 and reject at
//! every parse error it raises, including legacy errors the current HTML
//! standard dropped and its pre-`template` tree construction rules.

mod character_reference;
mod input;
mod tokenizer;
mod tree;

use self::input::InputStream;
use self::tokenizer::Tokenizer;

/// The first html5rdf parse error, which strict mode raises.
#[derive(Debug)]
pub(crate) struct Rejected;

/// An `rdf:HTML` lexical form as html5rdf's strict fragment parser sees it.
pub(crate) struct HtmlFragment;

impl HtmlFragment {
    /// True when html5rdf parses the fragment without any parse error.
    pub(crate) fn parses_strictly(lexical: &str) -> bool {
        InputStream::decode(lexical)
            .and_then(|input| Tokenizer::new(input).run())
            .is_ok()
    }
}

#[cfg(test)]
#[path = "html_fragment_tests.rs"]
mod tests;
