//! Normative document identities, not declarations of implemented conformance.

/// One selected module's frozen normative document identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Specification {
    /// Configuration key.
    pub module: &'static str,
    /// Exact version or dated edition.
    pub level: &'static str,
    /// Version-specific normative document URI.
    pub document: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Module {
    Rdf,
    Rdfs,
    Owl,
    Query,
    Update,
    Core,
    Sparql,
    Af,
    Inference,
}
impl Module {
    pub const ALL: [Self; 9] = [
        Self::Rdf,
        Self::Rdfs,
        Self::Owl,
        Self::Query,
        Self::Update,
        Self::Core,
        Self::Sparql,
        Self::Af,
        Self::Inference,
    ];
    pub const fn index(self) -> usize {
        self as usize
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rdf => "rdf",
            Self::Rdfs => "rdfs",
            Self::Owl => "owl",
            Self::Query => "sparql-query",
            Self::Update => "sparql-update",
            Self::Core => "shacl-core",
            Self::Sparql => "shacl-sparql",
            Self::Af => "shacl-af",
            Self::Inference => "shacl-inference",
        }
    }
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|module| module.key() == key)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub module: Module,
    pub level: &'static str,
    pub document: &'static str,
    pub rdf12: bool,
}
impl Entry {
    pub fn specification(&self) -> Specification {
        Specification {
            module: self.module.key(),
            level: self.level,
            document: self.document,
        }
    }
}

macro_rules! entry {
    ($module:ident, $level:literal, $document:literal, $rdf12:literal) => {
        Entry {
            module: Module::$module,
            level: $level,
            document: $document,
            rdf12: $rdf12,
        }
    };
}

const ENTRIES: [Entry; 15] = [
    entry!(
        Rdf,
        "1.1",
        "https://www.w3.org/TR/2014/REC-rdf11-concepts-20140225/",
        false
    ),
    entry!(
        Rdf,
        "1.2@2026-11-16",
        "https://www.w3.org/TR/2026/CRD-rdf12-concepts-20261116/",
        true
    ),
    entry!(
        Rdfs,
        "1.1",
        "https://www.w3.org/TR/2014/REC-rdf11-mt-20140225/",
        false
    ),
    entry!(
        Rdfs,
        "1.2@2026-09-24",
        "https://www.w3.org/TR/2026/CRD-rdf12-semantics-20260924/",
        true
    ),
    entry!(
        Owl,
        "2-rl",
        "https://www.w3.org/TR/2012/REC-owl2-profiles-20121211/#OWL_2_RL",
        false
    ),
    entry!(
        Query,
        "1.1",
        "https://www.w3.org/TR/2013/REC-sparql11-query-20130321/",
        false
    ),
    entry!(
        Query,
        "1.2@2026-12-01",
        "https://www.w3.org/TR/2026/WD-sparql12-query-20261201/",
        true
    ),
    entry!(
        Update,
        "1.1",
        "https://www.w3.org/TR/2013/REC-sparql11-update-20130321/",
        false
    ),
    entry!(
        Update,
        "1.2@2026-11-25",
        "https://www.w3.org/TR/2026/WD-sparql12-update-20261125/",
        true
    ),
    entry!(
        Core,
        "1.0",
        "https://www.w3.org/TR/2017/REC-shacl-20170720/#core-components",
        false
    ),
    entry!(
        Core,
        "1.2@2026-11-26",
        "https://www.w3.org/TR/2026/WD-shacl12-core-20261126/",
        true
    ),
    entry!(
        Sparql,
        "1.0",
        "https://www.w3.org/TR/2017/REC-shacl-20170720/#sparql-constraints",
        false
    ),
    entry!(
        Sparql,
        "1.2@2026-11-19",
        "https://www.w3.org/TR/2026/WD-shacl12-sparql-20261119/",
        true
    ),
    entry!(
        Af,
        "2017-06-08",
        "https://www.w3.org/TR/2017/NOTE-shacl-af-20170608/",
        false
    ),
    entry!(
        Inference,
        "1.2@2026-11-23",
        "https://www.w3.org/TR/2026/WD-shacl12-inference-rules-20261123/",
        true
    ),
];

pub(super) fn lookup(module: Module, level: &str) -> Option<&'static Entry> {
    ENTRIES
        .iter()
        .find(|entry| entry.module == module && entry.level == level)
}
