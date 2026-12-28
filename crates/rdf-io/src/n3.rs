//! What N3 says beyond RDF.

use oxrdf::TermRef;

/// A term of an N3 document with formulas or variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum N3Term<'a> {
    /// A term that RDF has too.
    Rdf(TermRef<'a>),
    /// The formula with this number.
    Formula(u64),
    /// A variable: the name after `?`, or for a name of `@forAll` what follows
    /// the `#` of its IRI, as in RDFLib.
    Variable(&'a str),
}

/// A statement of an N3 document with formulas or variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FormulaStatement<'a> {
    /// The number of the formula that has the statement, or zero for the
    /// document itself.
    pub formula: u64,
    /// The subject.
    pub subject: N3Term<'a>,
    /// The predicate.
    pub predicate: N3Term<'a>,
    /// The object.
    pub object: N3Term<'a>,
}
