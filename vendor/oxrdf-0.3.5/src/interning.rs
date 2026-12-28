//! Interning of RDF elements using Rodeo

use crate::vocab::xsd;
use crate::*;
use std::cmp::Ordering;
use std::collections::hash_map::{Entry, HashMap, RandomState};
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Interner {
    hasher: RandomState,
    string_for_hash: HashMap<u64, String, IdentityHasherBuilder>,
    string_for_blank_node_id: HashMap<u128, String>,
    languages: InternedLanguages,
    #[cfg(feature = "rdf-12")]
    triples: HashMap<InternedTriple, Triple>,
    insertions: Option<InsertionJournal>,
}

#[derive(Debug, Default)]
struct InsertionJournal {
    strings: Vec<u64>,
    blank_nodes: Vec<u128>,
    #[cfg(feature = "rdf-12")]
    triples: Vec<InternedTriple>,
    string_capacity: usize,
    blank_node_capacity: usize,
    language_count: usize,
    #[cfg(feature = "rdf-12")]
    triple_capacity: usize,
}

impl Clone for Interner {
    fn clone(&self) -> Self {
        Self {
            hasher: self.hasher.clone(),
            string_for_hash: self.string_for_hash.clone(),
            string_for_blank_node_id: self.string_for_blank_node_id.clone(),
            languages: self.languages.clone(),
            #[cfg(feature = "rdf-12")]
            triples: self.triples.clone(),
            // A clone is an independent snapshot, never part of the source's transaction.
            insertions: None,
        }
    }
}

impl Interner {
    pub(super) fn begin_insertions(&mut self) {
        assert!(self.insertions.is_none(), "Nested insertion transaction");
        self.insertions = Some(InsertionJournal {
            string_capacity: self.string_for_hash.capacity(),
            blank_node_capacity: self.string_for_blank_node_id.capacity(),
            language_count: self.languages.texts.len(),
            #[cfg(feature = "rdf-12")]
            triple_capacity: self.triples.capacity(),
            ..InsertionJournal::default()
        });
    }

    pub(super) fn finish_insertions(&mut self, commit: bool) {
        let journal = self.insertions.take().expect("No insertion transaction");
        if commit {
            return;
        }
        #[cfg(feature = "rdf-12")]
        {
            for key in journal.triples {
                self.triples.remove(&key);
            }
            self.triples.shrink_to(journal.triple_capacity);
        }
        for key in journal.strings {
            self.string_for_hash.remove(&key);
        }
        for key in journal.blank_nodes {
            self.string_for_blank_node_id.remove(&key);
        }
        self.languages.truncate(journal.language_count);
        self.string_for_hash.shrink_to(journal.string_capacity);
        self.string_for_blank_node_id
            .shrink_to(journal.blank_node_capacity);
    }

    #[expect(clippy::never_loop)]
    fn get_or_intern(&mut self, value: &str) -> Key {
        let mut hash = self.hash(value);
        loop {
            match self.string_for_hash.entry(hash) {
                Entry::Vacant(e) => {
                    if let Some(journal) = &mut self.insertions {
                        journal.strings.push(hash);
                    }
                    e.insert(value.into());
                    return Key(hash);
                }
                Entry::Occupied(e) => loop {
                    if e.get() == value {
                        return Key(hash);
                    } else if hash == u64::MAX - 1 {
                        hash = 0;
                    } else {
                        hash += 1;
                    }
                },
            }
        }
    }

    fn get(&self, value: &str) -> Option<Key> {
        let mut hash = self.hash(value);
        loop {
            let v = self.string_for_hash.get(&hash)?;
            if v == value {
                return Some(Key(hash));
            } else if hash == u64::MAX - 1 {
                hash = 0;
            } else {
                hash += 1;
            }
        }
    }

    fn hash(&self, value: &str) -> u64 {
        let hash = self.hasher.hash_one(value);
        if hash == u64::MAX { 0 } else { hash }
    }

    fn resolve(&self, key: Key) -> &str {
        &self.string_for_hash[&key.0]
    }
}

/// TURBO-PATCH: the spellings of language tags. Apart from the other strings, because a
/// tag and a literal may have the same text, and tags are equal without regard to case.
#[derive(Debug, Default, Clone)]
struct InternedLanguages {
    // bounded: one entry for each spelling of a tag, not for each literal.
    texts: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, LanguageId>,
    // The first spelling of each tag, which stands for the tag in comparisons.
    tags: HashMap<Language<Arc<str>>, u32>,
}

impl InternedLanguages {
    fn get(&self, language: Language<&str>) -> Option<LanguageId> {
        if let Some(id) = self.ids.get(language.as_str()) {
            return Some(*id);
        }
        // A search for another spelling: any text of the tag finds the same statements.
        let tag = *self.tags.get(&Language::new(language.as_str().into()))?;
        Some(LanguageId { tag, spelling: tag })
    }

    fn get_or_intern(&mut self, language: Language<&str>) -> LanguageId {
        if let Some(id) = self.ids.get(language.as_str()) {
            return *id;
        }
        let text = Arc::<str>::from(language.as_str());
        let spelling = u32::try_from(self.texts.len()).expect("fewer than 2^32 language tags");
        let tag = *self
            .tags
            .entry(Language::new(Arc::clone(&text)))
            .or_insert(spelling);
        let id = LanguageId { tag, spelling };
        self.texts.push(Arc::clone(&text));
        self.ids.insert(text, id);
        id
    }

    fn resolve(&self, id: LanguageId) -> &str {
        &self.texts[id.spelling as usize]
    }

    /// Forgets the spellings after the first `count`.
    fn truncate(&mut self, count: usize) {
        for (index, text) in self.texts.drain(count..).enumerate() {
            self.ids.remove(&text);
            if self.tags.get(&Language::new(Arc::clone(&text))) == Some(&((count + index) as u32)) {
                self.tags.remove(&Language::new(text));
            }
        }
    }
}

/// A language tag in the table: equal, ordered and hashed by the tag, not its spelling.
#[derive(Debug, Clone, Copy)]
pub struct LanguageId {
    tag: u32,
    spelling: u32,
}

impl LanguageId {
    fn next(self) -> Self {
        let tag = self.tag.saturating_add(1);
        Self { tag, spelling: tag }
    }
}

impl PartialEq for LanguageId {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag
    }
}

impl Eq for LanguageId {}

impl PartialOrd for LanguageId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LanguageId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.tag.cmp(&other.tag)
    }
}

impl Hash for LanguageId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.tag.hash(state);
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub struct Key(u64);

impl Key {
    fn first() -> Self {
        Self(0)
    }

    fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    fn impossible() -> Self {
        Self(u64::MAX)
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub struct InternedNamedNode {
    id: Key,
}

impl InternedNamedNode {
    pub fn encoded_into(named_node: NamedNodeRef<'_>, interner: &mut Interner) -> Self {
        Self {
            id: interner.get_or_intern(named_node.as_str()),
        }
    }

    pub fn encoded_from(named_node: NamedNodeRef<'_>, interner: &Interner) -> Option<Self> {
        Some(Self {
            id: interner.get(named_node.as_str())?,
        })
    }

    pub fn decode_from(self, interner: &Interner) -> NamedNodeRef<'_> {
        NamedNodeRef::new_unchecked(interner.resolve(self.id))
    }

    pub fn first() -> Self {
        Self { id: Key::first() }
    }

    pub fn next(self) -> Self {
        Self { id: self.id.next() }
    }

    pub fn impossible() -> Self {
        Self {
            id: Key::impossible(),
        }
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub enum InternedBlankNode {
    Number { id: u128 },
    Other { id: Key },
}

impl InternedBlankNode {
    pub fn encoded_into(blank_node: BlankNodeRef<'_>, interner: &mut Interner) -> Self {
        if let Some(id) = blank_node.unique_id() {
            if let Entry::Vacant(entry) = interner.string_for_blank_node_id.entry(id) {
                if let Some(journal) = &mut interner.insertions {
                    journal.blank_nodes.push(id);
                }
                entry.insert(blank_node.as_str().into());
            }
            Self::Number { id }
        } else {
            Self::Other {
                id: interner.get_or_intern(blank_node.as_str()),
            }
        }
    }

    pub fn encoded_from(blank_node: BlankNodeRef<'_>, interner: &Interner) -> Option<Self> {
        if let Some(id) = blank_node.unique_id() {
            interner
                .string_for_blank_node_id
                .contains_key(&id)
                .then_some(Self::Number { id })
        } else {
            Some(Self::Other {
                id: interner.get(blank_node.as_str())?,
            })
        }
    }

    pub fn decode_from(self, interner: &Interner) -> BlankNodeRef<'_> {
        match self {
            Self::Number { id } => {
                BlankNodeRef::from_numeric_id(id, &interner.string_for_blank_node_id[&id])
            }
            Self::Other { id } => BlankNodeRef::new_unchecked(interner.resolve(id)),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Number { id: u128::MAX } => Self::Other { id: Key::first() },
            Self::Number { id } => Self::Number {
                id: id.saturating_add(1),
            },
            Self::Other { id } => Self::Other { id: id.next() },
        }
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub enum InternedLiteral {
    String {
        value_id: Key,
    },
    LanguageTaggedString {
        value_id: Key,
        language_id: LanguageId,
    },
    #[cfg(feature = "rdf-12")]
    DirectionalLanguageTaggedString {
        value_id: Key,
        language_id: LanguageId,
        is_ltr: bool,
    },
    TypedLiteral {
        value_id: Key,
        datatype: InternedNamedNode,
    },
}

impl InternedLiteral {
    pub fn encoded_into(literal: LiteralRef<'_>, interner: &mut Interner) -> Self {
        let value_id = interner.get_or_intern(literal.value());
        if let Some(language) = literal.language_tag() {
            let language_id = interner.languages.get_or_intern(language);
            #[cfg(feature = "rdf-12")]
            if let Some(direction) = literal.direction() {
                return Self::DirectionalLanguageTaggedString {
                    value_id,
                    language_id,
                    is_ltr: direction == BaseDirection::Ltr,
                };
            }
            Self::LanguageTaggedString {
                value_id,
                language_id,
            }
        } else if literal.datatype() == xsd::STRING && !literal.has_explicit_datatype() {
            Self::String { value_id }
        } else {
            Self::TypedLiteral {
                value_id,
                datatype: InternedNamedNode::encoded_into(literal.datatype(), interner),
            }
        }
    }

    pub fn encoded_from(literal: LiteralRef<'_>, interner: &Interner) -> Option<Self> {
        let value_id = interner.get(literal.value())?;
        Some(if let Some(language) = literal.language_tag() {
            let language_id = interner.languages.get(language)?;
            #[cfg(feature = "rdf-12")]
            if let Some(direction) = literal.direction() {
                Self::DirectionalLanguageTaggedString {
                    value_id,
                    language_id,
                    is_ltr: direction == BaseDirection::Ltr,
                }
            } else {
                Self::LanguageTaggedString {
                    value_id,
                    language_id,
                }
            }
            #[cfg(not(feature = "rdf-12"))]
            Self::LanguageTaggedString {
                value_id,
                language_id,
            }
        } else if literal.datatype() == xsd::STRING && !literal.has_explicit_datatype() {
            Self::String { value_id }
        } else {
            Self::TypedLiteral {
                value_id,
                datatype: InternedNamedNode::encoded_from(literal.datatype(), interner)?,
            }
        })
    }

    pub fn decode_from<'a>(&self, interner: &'a Interner) -> LiteralRef<'a> {
        match self {
            Self::String { value_id } => {
                LiteralRef::new_simple_literal(interner.resolve(*value_id))
            }
            Self::LanguageTaggedString {
                value_id,
                language_id,
            } => LiteralRef::new_language_tagged_literal_unchecked(
                interner.resolve(*value_id),
                interner.languages.resolve(*language_id),
            ),
            #[cfg(feature = "rdf-12")]
            Self::DirectionalLanguageTaggedString {
                value_id,
                language_id,
                is_ltr,
            } => LiteralRef::new_directional_language_tagged_literal_unchecked(
                interner.resolve(*value_id),
                interner.languages.resolve(*language_id),
                if *is_ltr {
                    BaseDirection::Ltr
                } else {
                    BaseDirection::Rtl
                },
            ),
            Self::TypedLiteral { value_id, datatype } => LiteralRef::new_typed_literal(
                interner.resolve(*value_id),
                datatype.decode_from(interner),
            ),
        }
    }

    pub fn next(&self) -> Self {
        match self {
            Self::String { value_id } => Self::String {
                value_id: value_id.next(),
            },
            Self::LanguageTaggedString {
                value_id,
                language_id,
            } => Self::LanguageTaggedString {
                value_id: *value_id,
                language_id: language_id.next(),
            },
            #[cfg(feature = "rdf-12")]
            Self::DirectionalLanguageTaggedString {
                value_id,
                language_id,
                is_ltr,
            } => Self::DirectionalLanguageTaggedString {
                value_id: *value_id,
                language_id: if *is_ltr {
                    language_id.next()
                } else {
                    *language_id
                },
                is_ltr: !*is_ltr,
            },
            Self::TypedLiteral { value_id, datatype } => Self::TypedLiteral {
                value_id: *value_id,
                datatype: datatype.next(),
            },
        }
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub enum InternedNamedOrBlankNode {
    NamedNode(InternedNamedNode),
    BlankNode(InternedBlankNode),
}

impl InternedNamedOrBlankNode {
    pub fn encoded_into(node: NamedOrBlankNodeRef<'_>, interner: &mut Interner) -> Self {
        match node {
            NamedOrBlankNodeRef::NamedNode(node) => {
                Self::NamedNode(InternedNamedNode::encoded_into(node, interner))
            }
            NamedOrBlankNodeRef::BlankNode(node) => {
                Self::BlankNode(InternedBlankNode::encoded_into(node, interner))
            }
        }
    }

    pub fn encoded_from(node: NamedOrBlankNodeRef<'_>, interner: &Interner) -> Option<Self> {
        Some(match node {
            NamedOrBlankNodeRef::NamedNode(node) => {
                Self::NamedNode(InternedNamedNode::encoded_from(node, interner)?)
            }
            NamedOrBlankNodeRef::BlankNode(node) => {
                Self::BlankNode(InternedBlankNode::encoded_from(node, interner)?)
            }
        })
    }

    pub fn decode_from<'a>(&self, interner: &'a Interner) -> NamedOrBlankNodeRef<'a> {
        match self {
            Self::NamedNode(node) => NamedOrBlankNodeRef::NamedNode(node.decode_from(interner)),
            Self::BlankNode(node) => NamedOrBlankNodeRef::BlankNode(node.decode_from(interner)),
        }
    }

    pub fn first() -> Self {
        Self::NamedNode(InternedNamedNode::first())
    }

    pub fn next(&self) -> Self {
        match self {
            Self::NamedNode(node) => Self::NamedNode(node.next()),
            Self::BlankNode(node) => Self::BlankNode(node.next()),
        }
    }

    pub fn impossible() -> Self {
        Self::NamedNode(InternedNamedNode::impossible())
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Copy, Hash)]
pub enum InternedGraphName {
    DefaultGraph,
    NamedNode(InternedNamedNode),
    BlankNode(InternedBlankNode),
}

impl InternedGraphName {
    pub fn encoded_into(node: GraphNameRef<'_>, interner: &mut Interner) -> Self {
        match node {
            GraphNameRef::DefaultGraph => Self::DefaultGraph,
            GraphNameRef::NamedNode(node) => {
                Self::NamedNode(InternedNamedNode::encoded_into(node, interner))
            }
            GraphNameRef::BlankNode(node) => {
                Self::BlankNode(InternedBlankNode::encoded_into(node, interner))
            }
        }
    }

    pub fn encoded_from(node: GraphNameRef<'_>, interner: &Interner) -> Option<Self> {
        Some(match node {
            GraphNameRef::DefaultGraph => Self::DefaultGraph,
            GraphNameRef::NamedNode(node) => {
                Self::NamedNode(InternedNamedNode::encoded_from(node, interner)?)
            }
            GraphNameRef::BlankNode(node) => {
                Self::BlankNode(InternedBlankNode::encoded_from(node, interner)?)
            }
        })
    }

    pub fn decode_from<'a>(&self, interner: &'a Interner) -> GraphNameRef<'a> {
        match self {
            Self::DefaultGraph => GraphNameRef::DefaultGraph,
            Self::NamedNode(node) => GraphNameRef::NamedNode(node.decode_from(interner)),
            Self::BlankNode(node) => GraphNameRef::BlankNode(node.decode_from(interner)),
        }
    }

    pub fn first() -> Self {
        Self::DefaultGraph
    }

    pub fn next(&self) -> Self {
        match self {
            Self::DefaultGraph => Self::NamedNode(InternedNamedNode::first()),
            Self::NamedNode(node) => Self::NamedNode(node.next()),
            Self::BlankNode(node) => Self::BlankNode(node.next()),
        }
    }

    pub fn impossible() -> Self {
        Self::NamedNode(InternedNamedNode::impossible())
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Hash)]
pub enum InternedTerm {
    NamedNode(InternedNamedNode),
    BlankNode(InternedBlankNode),
    Literal(InternedLiteral),
    #[cfg(feature = "rdf-12")]
    Triple(Box<InternedTriple>),
}

impl InternedTerm {
    pub fn encoded_into(term: TermRef<'_>, interner: &mut Interner) -> Self {
        match term {
            TermRef::NamedNode(term) => {
                Self::NamedNode(InternedNamedNode::encoded_into(term, interner))
            }
            TermRef::BlankNode(term) => {
                Self::BlankNode(InternedBlankNode::encoded_into(term, interner))
            }
            TermRef::Literal(term) => Self::Literal(InternedLiteral::encoded_into(term, interner)),
            #[cfg(feature = "rdf-12")]
            TermRef::Triple(triple) => Self::Triple(Box::new(InternedTriple::encoded_into(
                triple.as_ref(),
                interner,
            ))),
        }
    }

    pub fn encoded_from(term: TermRef<'_>, interner: &Interner) -> Option<Self> {
        Some(match term {
            TermRef::NamedNode(term) => {
                Self::NamedNode(InternedNamedNode::encoded_from(term, interner)?)
            }
            TermRef::BlankNode(term) => {
                Self::BlankNode(InternedBlankNode::encoded_from(term, interner)?)
            }
            TermRef::Literal(term) => Self::Literal(InternedLiteral::encoded_from(term, interner)?),
            #[cfg(feature = "rdf-12")]
            TermRef::Triple(triple) => Self::Triple(Box::new(InternedTriple::encoded_from(
                triple.as_ref(),
                interner,
            )?)),
        })
    }

    pub fn decode_from<'a>(&self, interner: &'a Interner) -> TermRef<'a> {
        match self {
            Self::NamedNode(term) => TermRef::NamedNode(term.decode_from(interner)),
            Self::BlankNode(term) => TermRef::BlankNode(term.decode_from(interner)),
            Self::Literal(term) => TermRef::Literal(term.decode_from(interner)),
            #[cfg(feature = "rdf-12")]
            Self::Triple(triple) => TermRef::Triple(&interner.triples[triple.as_ref()]),
        }
    }

    pub fn first() -> Self {
        Self::NamedNode(InternedNamedNode::first())
    }

    pub fn next(&self) -> Self {
        match self {
            Self::NamedNode(node) => Self::NamedNode(node.next()),
            Self::BlankNode(node) => Self::BlankNode(node.next()),
            Self::Literal(node) => Self::Literal(node.next()),
            #[cfg(feature = "rdf-12")]
            Self::Triple(triple) => Self::Triple(Box::new(triple.next())),
        }
    }

    pub fn impossible() -> Self {
        Self::NamedNode(InternedNamedNode::impossible())
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd, Debug, Clone, Hash)]
pub struct InternedTriple {
    pub subject: InternedNamedOrBlankNode,
    pub predicate: InternedNamedNode,
    pub object: InternedTerm,
}

#[cfg(feature = "rdf-12")]
impl InternedTriple {
    pub fn encoded_into(triple: TripleRef<'_>, interner: &mut Interner) -> Self {
        let interned_triple = Self {
            subject: InternedNamedOrBlankNode::encoded_into(triple.subject, interner),
            predicate: InternedNamedNode::encoded_into(triple.predicate, interner),
            object: InternedTerm::encoded_into(triple.object, interner),
        };
        if let Entry::Vacant(entry) = interner.triples.entry(interned_triple.clone()) {
            if let Some(journal) = &mut interner.insertions {
                journal.triples.push(interned_triple.clone());
            }
            entry.insert(triple.into_owned());
        }
        interned_triple
    }

    pub fn encoded_from(triple: TripleRef<'_>, interner: &Interner) -> Option<Self> {
        let interned_triple = Self {
            subject: InternedNamedOrBlankNode::encoded_from(triple.subject, interner)?,
            predicate: InternedNamedNode::encoded_from(triple.predicate, interner)?,
            object: InternedTerm::encoded_from(triple.object, interner)?,
        };
        interner
            .triples
            .contains_key(&interned_triple)
            .then_some(interned_triple)
    }

    pub fn next(&self) -> Self {
        Self {
            subject: self.subject,
            predicate: self.predicate,
            object: self.object.next(),
        }
    }
}

#[derive(Default, Clone)]
struct IdentityHasherBuilder;

impl BuildHasher for IdentityHasherBuilder {
    type Hasher = IdentityHasher;

    fn build_hasher(&self) -> Self::Hasher {
        Self::Hasher::default()
    }
}

#[derive(Default)]
struct IdentityHasher {
    value: u64,
}

impl Hasher for IdentityHasher {
    fn finish(&self) -> u64 {
        self.value
    }

    fn write(&mut self, _bytes: &[u8]) {
        unreachable!("Should only be used on u64 values")
    }

    fn write_u64(&mut self, i: u64) {
        self.value = i
    }
}
