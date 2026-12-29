//! Lexical validity of diagnostic literals, and the failures of value comparison.

use oxigraph::model::Literal;

use super::lexical_space::LexicalSpace;
use super::{LexicalContext, cardinality, decimal, uri_reference};
use crate::graph::{RDF, XSD};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::inference) enum LexicalResult {
    Valid,
    Diagnostic,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LexicalFailure {
    DecimalInvalidComparison,
}

/// The texts that RDFLib writes for INF, -INF and NaN when it reads a file.
///
/// XML Schema has no such spelling, but the valid original is gone by the time the
/// rules see the graph. This exception belongs to the owlrl rules only; the lexical
/// spaces themselves stay as the standard defines them (ADR 0095).
const RDFLIB_NON_FINITE: [&str; 3] = ["inf", "-inf", "nan"];

/// Whether dt-not-type accepts a literal: its text is in the lexical space of its
/// datatype, or is RDFLib's spelling of a value that isn't finite. An xsd:anyURI also
/// has to pass owlrl's check of a URI reference (ADR 0095).
pub(in crate::inference) fn check(literal: &Literal, context: &LexicalContext) -> LexicalResult {
    let datatype = literal.datatype();
    let value = literal.value();
    let space = if let Some(name) = datatype.as_str().strip_prefix(XSD) {
        // The original converts these texts with decimal, and its callers can see
        // the status flags that this raises.
        match name {
            "decimal" => decimal::record_construction(value, &context.decimal),
            "float" | "double" => {
                decimal::record_range_check(value, &context.decimal);
                if RDFLIB_NON_FINITE.contains(&value) {
                    return LexicalResult::Valid;
                }
            }
            "anyURI" if !uri_reference::accepted(value) => return LexicalResult::Diagnostic,
            _ => {}
        }
        LexicalSpace::xsd(name)
    } else {
        datatype
            .as_str()
            .strip_prefix(RDF)
            .and_then(LexicalSpace::rdf)
    };
    if space.is_none_or(|space| space.contains(value)) {
        LexicalResult::Valid
    } else {
        LexicalResult::Diagnostic
    }
}

pub(in crate::inference) fn cardinality_zero(
    literal: &Literal,
    context: &LexicalContext,
) -> Result<bool, LexicalFailure> {
    cardinality::zero(literal, context)
}
