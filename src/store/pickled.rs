//! The bytes of a store inside a Python pickle (ADR 0099).
//!
//! ```text
//! mark, format number (4 bytes), conformance profile
//! number of named graphs (8 bytes), their names
//! number of statements (8 bytes), subject, predicate, object and graph of each
//! BLAKE3 hash of all that comes before it
//! ```
//!
//! A term is written in full where it first occurs, and then by its number. Whole numbers are
//! little-endian; the short ones are LEB128. Any change of this form raises [`FORMAT`].
use std::collections::HashMap;

use oxigraph::model::{
    BaseDirection, BlankNode, GeneralizedQuadRef, GraphName, GraphNameRef, Literal, NamedNode,
    NamedOrBlankNode, NamedOrBlankNodeRef, SpelledTerm, Term, Triple,
};
use oxigraph::store::Store;
use pyshacl_turbo_engine::GraphRead;
use rdf_structural_model::NestingDepth;

use super::operations::{invalid, runtime};
use crate::rdf12::NestingTooDeep;
use crate::{Error, Result};

const MARK: [u8; 8] = *b"\x89rdfturb";
const FORMAT: u32 = 1;

const IRI: u64 = 0;
const BLANK: u64 = 1;
const PLAIN: u64 = 2;
const TYPED: u64 = 3;
const LANGUAGE: u64 = 4;
const LEFT_TO_RIGHT: u64 = 5;
const RIGHT_TO_LEFT: u64 = 6;
const TRIPLE: u64 = 7;
const DEFAULT_GRAPH: u64 = 8;
/// From here on, the number of a term that was written before.
const KNOWN: u64 = 9;

fn damaged() -> Error {
    Error::Invalid("This pickled graph is cut or damaged".into())
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    // bounded: each different term of the store once, as the store itself holds them.
    // Equal terms can spell a language tag in two ways, and each keeps its own.
    numbers: HashMap<SpelledTerm<Term>, u64>,
}

/// All statements and named graphs of `source`, for a store with the profile `conformance`.
pub(super) fn write(source: &(impl GraphRead + ?Sized), conformance: &str) -> Result<Vec<u8>> {
    let mut writer = Writer::default();
    writer.bytes.extend(MARK);
    writer.bytes.extend(FORMAT.to_le_bytes());
    writer.text(conformance);
    writer.counted(source.named_graphs(), |writer, graph| {
        writer.term(graph?.into());
        Ok(())
    })?;
    writer.counted(
        source.matching_quads(None, None, None, None),
        |writer, quad| {
            let quad = quad?;
            writer.term(quad.subject);
            writer.term(quad.predicate);
            writer.term(quad.object);
            match quad.graph_name {
                GraphName::DefaultGraph => writer.number(DEFAULT_GRAPH),
                GraphName::NamedNode(name) => writer.term(name.into()),
                GraphName::BlankNode(name) => writer.term(name.into()),
            }
            Ok(())
        },
    )?;
    let hash = blake3::hash(&writer.bytes);
    writer.bytes.extend(hash.as_bytes());
    Ok(writer.bytes)
}

impl Writer {
    /// Write the number of `items` and then each of them.
    fn counted<T>(
        &mut self,
        items: impl Iterator<Item = T>,
        mut write: impl FnMut(&mut Self, T) -> Result<()>,
    ) -> Result<()> {
        let place = self.bytes.len();
        let mut count = 0_u64;
        self.bytes.extend(count.to_le_bytes());
        for item in items {
            write(self, item)?;
            count += 1;
        }
        self.bytes[place..place + size_of::<u64>()].copy_from_slice(&count.to_le_bytes());
        Ok(())
    }

    fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.bytes.push(number.to_le_bytes()[0] | 0x80);
            number >>= 7;
        }
        self.bytes.push(number.to_le_bytes()[0]);
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.bytes.extend(text.as_bytes());
    }

    fn tagged(&mut self, tag: u64, text: &str) {
        self.number(tag);
        self.text(text);
    }

    fn term(&mut self, term: Term) {
        let term = SpelledTerm(term);
        if let Some(number) = self.numbers.get(&term) {
            self.number(KNOWN + number);
            return;
        }
        self.in_full(&term.0);
        self.numbers.insert(term, self.numbers.len() as u64);
    }

    fn in_full(&mut self, term: &Term) {
        match term {
            Term::NamedNode(node) => self.tagged(IRI, node.as_str()),
            Term::BlankNode(node) => self.tagged(BLANK, node.as_str()),
            Term::Literal(literal) => self.literal(literal),
            Term::Triple(triple) => {
                // Its parts have no numbers: they could grow without bounds when read.
                self.number(TRIPLE);
                self.in_full(&triple.subject.clone().into());
                self.in_full(&triple.predicate.clone().into());
                self.in_full(&triple.object);
            }
        }
    }

    fn literal(&mut self, literal: &Literal) {
        if let Some(language) = literal.language_tag() {
            let tag = match literal.direction() {
                None => LANGUAGE,
                Some(BaseDirection::Ltr) => LEFT_TO_RIGHT,
                Some(BaseDirection::Rtl) => RIGHT_TO_LEFT,
            };
            self.tagged(tag, literal.value());
            self.text(language.text());
        } else if literal.has_explicit_datatype() {
            self.tagged(TYPED, literal.value());
            self.term(literal.datatype().into_owned().into());
        } else {
            self.tagged(PLAIN, literal.value());
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    // bounded: each term of the pickle once; the text in it has the same size.
    terms: Vec<Term>,
}

/// The store that [`write`] wrote, complete or not at all, and the name of its profile.
pub(super) fn read(source: &[u8]) -> Result<(Store, String)> {
    let numbered = source.strip_prefix(&MARK).ok_or_else(damaged)?;
    let (format, _) = numbered.split_first_chunk().ok_or_else(damaged)?;
    let format = u32::from_le_bytes(*format);
    if format != FORMAT {
        return Err(Error::Invalid(format!(
            "This pickled graph has format {format}, but this version of rdflib-turbo reads \
             format {FORMAT}. Write the graph as N-Quads instead of pickling it"
        )));
    }
    let (content, hash) = source.split_last_chunk().ok_or_else(damaged)?;
    if blake3::hash(content) != blake3::Hash::from_bytes(*hash) {
        return Err(damaged());
    }
    let mut reader = Reader {
        rest: content
            .get(MARK.len() + size_of::<u32>()..)
            .ok_or_else(damaged)?,
        terms: Vec::new(),
    };
    let conformance = reader.text()?;
    let store = Store::new().map_err(runtime)?;
    let mut output = store.start_transaction().map_err(runtime)?;
    for _ in 0..reader.count()? {
        let graph = reader.term()?;
        output.insert_named_graph(reader.graph_name(graph)?);
    }
    for _ in 0..reader.count()? {
        let (subject, predicate, object) = (reader.term()?, reader.term()?, reader.term()?);
        let graph = reader.term_or_default()?;
        output.insert_generalized(GeneralizedQuadRef {
            subject: reader.terms[subject].as_ref(),
            predicate: reader.terms[predicate].as_ref(),
            object: reader.terms[object].as_ref(),
            graph_name: match graph {
                None => GraphNameRef::DefaultGraph,
                Some(graph) => reader.graph_name(graph)?.into(),
            },
        });
    }
    if !reader.rest.is_empty() {
        return Err(damaged());
    }
    output.commit().map_err(runtime)?;
    Ok((store, conformance))
}

impl Reader<'_> {
    fn count(&mut self) -> Result<u64> {
        let (count, rest) = self.rest.split_first_chunk().ok_or_else(damaged)?;
        self.rest = rest;
        Ok(u64::from_le_bytes(*count))
    }

    fn number(&mut self) -> Result<u64> {
        let mut number = 0_u64;
        for shift in (0..u64::BITS).step_by(7) {
            let (byte, rest) = self.rest.split_first().ok_or_else(damaged)?;
            self.rest = rest;
            let part = u64::from(byte & 0x7F);
            if part.leading_zeros() < shift {
                break;
            }
            number |= part << shift;
            if byte & 0x80 == 0 {
                return Ok(number);
            }
        }
        Err(damaged())
    }

    fn text(&mut self) -> Result<String> {
        let length = usize::try_from(self.number()?).map_err(|_| damaged())?;
        let (text, rest) = self.rest.split_at_checked(length).ok_or_else(damaged)?;
        self.rest = rest;
        Ok(std::str::from_utf8(text).map_err(|_| damaged())?.to_owned())
    }

    /// The place in `terms` of the next term.
    fn term(&mut self) -> Result<usize> {
        self.term_or_default()?.ok_or_else(damaged)
    }

    fn term_or_default(&mut self) -> Result<Option<usize>> {
        let tag = self.number()?;
        if tag == DEFAULT_GRAPH {
            return Ok(None);
        }
        if let Some(known) = tag.checked_sub(KNOWN) {
            let place = usize::try_from(known).map_err(|_| damaged())?;
            return (place < self.terms.len())
                .then_some(Some(place))
                .ok_or_else(damaged);
        }
        let term = self.in_full(tag, NestingDepth::ROOT)?;
        self.terms.push(term);
        Ok(Some(self.terms.len() - 1))
    }

    fn part(&mut self, depth: NestingDepth) -> Result<Term> {
        let tag = self.number()?;
        self.in_full(tag, depth)
    }

    fn in_full(&mut self, tag: u64, depth: NestingDepth) -> Result<Term> {
        Ok(match tag {
            IRI => NamedNode::new_unchecked(self.text()?).into(),
            BLANK => BlankNode::new_unchecked(self.text()?).into(),
            PLAIN => Literal::new_simple_literal(self.text()?).into(),
            TYPED => {
                let value = self.text()?;
                let datatype = self.term()?;
                let Term::NamedNode(datatype) = &self.terms[datatype] else {
                    return Err(damaged());
                };
                Literal::new_typed_literal(value, datatype.clone()).into()
            }
            LANGUAGE => Literal::new_language_tagged_literal(self.text()?, self.text()?)
                .map_err(invalid)?
                .into(),
            LEFT_TO_RIGHT => self.directional(BaseDirection::Ltr)?,
            RIGHT_TO_LEFT => self.directional(BaseDirection::Rtl)?,
            TRIPLE => {
                let depth = NestingTooDeep::descend(depth)?;
                let subject = match self.part(depth)? {
                    Term::NamedNode(node) => NamedOrBlankNode::from(node),
                    Term::BlankNode(node) => NamedOrBlankNode::from(node),
                    _ => return Err(damaged()),
                };
                let Term::NamedNode(predicate) = self.part(depth)? else {
                    return Err(damaged());
                };
                Triple::new(subject, predicate, self.part(depth)?).into()
            }
            _ => return Err(damaged()),
        })
    }

    fn directional(&mut self, direction: BaseDirection) -> Result<Term> {
        Ok(
            Literal::new_directional_language_tagged_literal(self.text()?, self.text()?, direction)
                .map_err(invalid)?
                .into(),
        )
    }

    fn graph_name(&self, place: usize) -> Result<NamedOrBlankNodeRef<'_>> {
        match &self.terms[place] {
            Term::NamedNode(node) => Ok(node.as_ref().into()),
            Term::BlankNode(node) => Ok(node.as_ref().into()),
            _ => Err(damaged()),
        }
    }
}

#[cfg(test)]
#[path = "pickled_tests.rs"]
mod tests;
