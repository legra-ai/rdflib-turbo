//! Deterministic generated storage terms covering every term kind and spelling.
use oxigraph::model::vocab::{rdf, xsd};
#[cfg(feature = "rdf-12")]
use oxigraph::model::{BaseDirection, NamedOrBlankNode, Triple};
use oxigraph::model::{BlankNode, GeneralizedQuad, GraphName, Literal, NamedNode, Term};

/// Lexical forms that canonicalizing stores rewrite, plus inline and
/// dictionary-sized payloads (the store inlines up to 15 bytes).
pub const LEXICAL: &[&str] = &[
    "",
    "a",
    "01",
    "+1",
    "1.50",
    "1E0",
    "1",
    "  padded  ",
    "line\nbreak \"quoted\" \\ tab\t",
    "çå 漢字 🦀",
    "exactly-15-byte",
    "a lexical form far longer than any inline small string encoding",
];

/// IRIs, including dictionary-sized ones.
pub const IRIS: &[&str] = &[
    "http://example.com/s",
    "urn:x",
    "https://example.org/a/considerably/longer/path?with=query#and-fragment",
];

/// Blank-node labels, including a numeric-looking one the store packs.
pub const BLANKS: &[&str] = &[
    "b0",
    "N9f86d081884c7d65",
    "0123456789abcdef0123456789abcdef",
];

/// Language tags as storage spells them (lowercased on construction).
pub const LANGUAGES: &[&str] = &["en", "en-us", "zh-hant-tw", "x-private-use-tag"];

/// A small deterministic generator (xorshift64*), so failures reproduce.
pub struct Corpus(u64);

impl Corpus {
    pub const fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn pick<'a, T>(&mut self, values: &'a [T]) -> &'a T {
        let index = usize::try_from(self.next() % values.len() as u64).expect("small index");
        &values[index]
    }

    pub fn iri(&mut self) -> NamedNode {
        NamedNode::new_unchecked(*self.pick(IRIS))
    }

    pub fn blank(&mut self) -> BlankNode {
        BlankNode::new_unchecked(*self.pick(BLANKS))
    }

    pub fn literal(&mut self) -> Literal {
        let value = *self.pick(LEXICAL);
        let datatypes = [
            xsd::STRING,
            xsd::INTEGER,
            xsd::DECIMAL,
            xsd::DOUBLE,
            xsd::BOOLEAN,
            xsd::DATE_TIME,
            rdf::XML_LITERAL,
        ];
        match self.next() % 5 {
            0 => Literal::new_simple_literal(value),
            1 => Literal::new_typed_literal(value, *self.pick(&datatypes)),
            2 => Literal::new_typed_literal(value, NamedNode::new_unchecked("urn:datatype:custom")),
            3 => Literal::new_language_tagged_literal_unchecked(value, *self.pick(LANGUAGES)),
            _ => self.directional(value),
        }
    }

    #[cfg(feature = "rdf-12")]
    fn directional(&mut self, value: &str) -> Literal {
        let direction = if self.next().is_multiple_of(2) {
            BaseDirection::Ltr
        } else {
            BaseDirection::Rtl
        };
        Literal::new_directional_language_tagged_literal_unchecked(
            value,
            *self.pick(LANGUAGES),
            direction,
        )
    }

    #[cfg(not(feature = "rdf-12"))]
    fn directional(&mut self, value: &str) -> Literal {
        Literal::new_typed_literal(value, xsd::STRING)
    }

    /// Any term; triple terms nest at most `depth` levels.
    pub fn term(&mut self, depth: u8) -> Term {
        match self.next() % 4 {
            0 => self.iri().into(),
            1 => self.blank().into(),
            2 => self.literal().into(),
            _ => self.triple_term(depth),
        }
    }

    #[cfg(feature = "rdf-12")]
    fn triple_term(&mut self, depth: u8) -> Term {
        if depth == 0 {
            return self.iri().into();
        }
        let subject: NamedOrBlankNode = if self.next().is_multiple_of(2) {
            self.iri().into()
        } else {
            self.blank().into()
        };
        Triple::new(subject, self.iri(), self.term(depth - 1)).into()
    }

    #[cfg(not(feature = "rdf-12"))]
    fn triple_term(&mut self, _: u8) -> Term {
        self.literal().into()
    }

    pub fn graph(&mut self) -> GraphName {
        match self.next() % 3 {
            0 => GraphName::DefaultGraph,
            1 => self.iri().into(),
            _ => self.blank().into(),
        }
    }

    /// A generalized quad: literals, blank nodes and triple terms may occupy
    /// the subject and predicate positions (ADR 0065).
    pub fn quad(&mut self) -> GeneralizedQuad {
        GeneralizedQuad::new(self.term(3), self.term(3), self.term(3), self.graph())
    }
}
