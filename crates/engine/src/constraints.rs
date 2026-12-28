use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

use num_bigint::{BigInt, Sign};
use oxigraph::model::*;
use oxigraph::sparql::{PreparedSparqlQuery, SparqlEvaluator};
use regex_syntax::hir::{Class, ClassUnicode, HirKind};

use crate::declaration::{DeclarationKind, DeclaredIn};
use crate::graph::*;
use crate::model::{NamedOrList, NodeKindParameter};
use crate::path::{Path, rdf_list};
use crate::shape_selection::ShapeReferences;
#[path = "type_parameters.rs"]
mod type_parameters;
use crate::{Error, GraphRead, Result};

/// Compiler-local Unicode scalar policy; no Python objects or graph state.
#[derive(Clone, Copy)]
pub(crate) struct DecimalDigitPolicy(fn(char) -> Option<u8>);

impl DecimalDigitPolicy {
    pub(crate) fn new(non_ascii: fn(char) -> Option<u8>) -> Self {
        Self(non_ascii)
    }

    pub(crate) fn decimal(self, ch: char) -> Option<u8> {
        if ch.is_ascii_digit() {
            Some(ch as u8 - b'0')
        } else {
            (self.0)(ch)
        }
    }
}

impl Default for DecimalDigitPolicy {
    fn default() -> Self {
        Self(decimal_digit)
    }
}

#[path = "constraint_list.rs"]
mod membership_list;

#[cfg(test)]
#[path = "constraints_tests.rs"]
mod coverage_tests;

#[cfg(test)]
#[path = "constraint_load_error_tests.rs"]
mod constraint_load_error_tests;

pub(crate) enum Constraint {
    NodeExpression {
        expression: crate::expression::NodeExpression,
        node: Term,
        messages: Vec<Term>,
    },
    Sparql(Box<crate::sparql::SparqlConstraint>),
    Count {
        minimum: bool,
        count: IntegerParameter,
    },
    HasValue(Term),
    Class(NamedOrList<Term>),
    Datatype(NamedOrList<NamedNode>),
    NodeKind(NodeKindParameter),
    Pattern(crate::pattern::Pattern),
    Range {
        bound: Term,
        operator: crate::ComparisonOperator,
        component: &'static str,
        query: Box<PreparedSparqlQuery>,
    },
    Length {
        minimum: bool,
        count: IntegerParameter,
    },
    LanguageIn(Vec<String>),
    UniqueLang,
    UniqueValuesFor(Vec<NamedNode>),
    SingleLine,
    MemberShape(usize),
    ListLength {
        minimum: bool,
        count: IntegerParameter,
    },
    UniqueMembers(bool),
    In(HashSet<Term>),
    Pair {
        kind: &'static str,
        path: Path,
        ordering: Option<PairOrdering>,
    },
    Logical {
        kind: &'static str,
        shapes: Vec<usize>,
    },
    Node(usize),
    Qualified {
        shape: usize,
        minimum: Option<IntegerParameter>,
        maximum: Option<IntegerParameter>,
        disjoint: bool,
        siblings: Vec<usize>,
    },
    Closed(HashSet<NamedNode>),
}

pub(crate) fn named(term: Term, context: &str) -> Result<NamedNode> {
    match term {
        Term::NamedNode(n) => Ok(n),
        _ => Err(Error::Invalid(format!("{context} requires an IRI"))),
    }
}

/// Keep the exact declaration alongside its arbitrary-precision comparison value.
pub(crate) struct IntegerParameter {
    pub literal: Literal,
    pub number: BigInt,
}

impl IntegerParameter {
    fn list(term: Term, name: &str) -> Result<Self> {
        let invalid = || Error::Invalid(format!("sh:{name} requires a non-negative xsd:integer"));
        let Term::Literal(literal) = term else {
            return Err(invalid());
        };
        if literal.datatype() != iri(XSD, "integer").as_ref() {
            return Err(invalid());
        }
        let lexical = literal.value().trim_matches([' ', '\t', '\r', '\n']);
        let digits = lexical
            .strip_prefix('+')
            .or_else(|| lexical.strip_prefix('-'))
            .unwrap_or(lexical);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid());
        }
        let number: BigInt = lexical.parse().map_err(|_| invalid())?;
        if number.sign() == Sign::Minus {
            return Err(invalid());
        }
        Ok(Self { literal, number })
    }

    pub fn allows(&self, size: usize, minimum: bool) -> bool {
        let size = BigInt::from(size);
        if minimum {
            size >= self.number
        } else {
            size <= self.number
        }
    }

    pub fn is_zero(&self) -> bool {
        self.number.sign() == Sign::NoSign
    }
}

impl fmt::Display for IntegerParameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Python bool is an int subclass in qualified-count declarations.
        if self.literal.datatype() == iri(XSD, "boolean").as_ref() {
            f.write_str(if self.is_zero() { "False" } else { "True" })
        } else {
            self.number.fmt(f)
        }
    }
}

#[cfg(test)]
fn integer(term: Term, name: &str) -> Result<IntegerParameter> {
    integer_with_policy(term, name, Default::default())
}

fn integer_with_policy(
    term: Term,
    name: &str,
    digits: DecimalDigitPolicy,
) -> Result<IntegerParameter> {
    let malformed = || IntegerFault::Malformed.error(name);
    let Term::Literal(literal) = &term else {
        return Err(malformed());
    };
    let kind = literal.datatype().as_str().strip_prefix(XSD);
    let qualified = matches!(name, "qualifiedMinCount" | "qualifiedMaxCount");
    let length = matches!(name, "minLength" | "maxLength");
    let number = if qualified && kind == Some("boolean") {
        match literal.value() {
            "true" | "1" => BigInt::from(1),
            "false" | "0" => BigInt::from(0),
            _ => return Err(malformed()),
        }
    } else {
        let integer_kind = matches!(
            kind,
            Some(
                "integer"
                    | "int"
                    | "long"
                    | "short"
                    | "byte"
                    | "unsignedLong"
                    | "unsignedInt"
                    | "unsignedShort"
                    | "unsignedByte"
                    | "nonNegativeInteger"
                    | "positiveInteger"
                    | "nonPositiveInteger"
                    | "negativeInteger"
            )
        );
        if !integer_kind
            || (!qualified && !length && kind != Some("integer"))
            // The pinned reference's length whitelist excludes xsd:byte.
            || (length && kind == Some("byte"))
        {
            return Err(malformed());
        }
        let number = integer_lexical_with_policy(literal.value(), digits)
            .ok_or_else(|| IntegerFault::Unconvertible.error(name))?;
        // RDFLib marks out-of-range derived-integer literals ill-typed; only
        // the reference's length components reject ill-typed literals.
        if length && !kind.is_some_and(|kind| integer_datatype_admits(kind, &number)) {
            return Err(malformed());
        }
        // The reference rejects these length datatypes as non-positive even
        // for zero, after its ill-typed lexical check.
        if length && matches!(kind, Some("negativeInteger" | "nonPositiveInteger")) {
            return Err(IntegerFault::Negative.error(name));
        }
        number
    };
    if !qualified && number.sign() == Sign::Minus {
        return Err(IntegerFault::Negative.error(name));
    }
    Ok(IntegerParameter {
        literal: literal.clone(),
        number,
    })
}

fn integer_datatype_admits(kind: &str, number: &BigInt) -> bool {
    let (min, max): (Option<BigInt>, Option<BigInt>) = match kind {
        "long" => (Some(i64::MIN.into()), Some(i64::MAX.into())),
        "int" => (Some(i32::MIN.into()), Some(i32::MAX.into())),
        "short" => (Some(i16::MIN.into()), Some(i16::MAX.into())),
        "byte" => (Some(i8::MIN.into()), Some(i8::MAX.into())),
        "unsignedLong" => (Some(0.into()), Some(u64::MAX.into())),
        "unsignedInt" => (Some(0.into()), Some(u32::MAX.into())),
        "unsignedShort" => (Some(0.into()), Some(u16::MAX.into())),
        "unsignedByte" => (Some(0.into()), Some(u8::MAX.into())),
        "nonNegativeInteger" => (Some(0.into()), None),
        "positiveInteger" => (Some(1.into()), None),
        "nonPositiveInteger" => (None, Some(0.into())),
        "negativeInteger" => (None, Some((-1).into())),
        _ => (None, None),
    };
    min.is_none_or(|n| *number >= n) && max.is_none_or(|n| *number <= n)
}

/// Why an integer constraint parameter failed to load, keyed to the pinned
/// pySHACL reference's per-component `ConstraintLoadError` wording.
#[derive(Clone, Copy)]
enum IntegerFault {
    /// Not a literal of an accepted integer datatype.
    Malformed,
    /// An accepted datatype whose value is below the component's minimum.
    Negative,
    /// An accepted datatype whose lexical form the host cannot convert.
    Unconvertible,
}

impl IntegerFault {
    fn error(self, name: &str) -> Error {
        let link = match name {
            "minCount" => "https://www.w3.org/TR/shacl/#MinCountConstraintComponent",
            "maxCount" => "https://www.w3.org/TR/shacl/#MaxCountConstraintComponent",
            "minLength" => "https://www.w3.org/TR/shacl/#MinLengthConstraintComponent",
            "maxLength" => "https://www.w3.org/TR/shacl/#MaxLengthConstraintComponent",
            "qualifiedMinCount" | "qualifiedMaxCount" => {
                "https://www.w3.org/TR/shacl/#QualifiedValueShapeConstraintComponent"
            }
            _ => unreachable!("only integer constraint parameters use this parser"),
        };
        let message = match (self, name) {
            (Self::Unconvertible, "minCount" | "maxCount") => {
                return Error::TypeError(
                    "int() argument must be a string, a bytes-like object or a real number, not 'NoneType'",
                );
            }
            (Self::Malformed, "minCount") => {
                "MinCountConstraintComponent sh:minCount must be a literal with datatype xsd:integer."
            }
            (Self::Negative, "minCount") => {
                "MinCountConstraintComponent sh:minCount must be an integer >= 0."
            }
            (Self::Malformed, "maxCount") => {
                "MaxCountConstraintComponent sh:maxCount must be a literal with datatype xsd:integer."
            }
            (Self::Negative, "maxCount") => {
                "MaxCountConstraintComponent sh:maxCount must be an integer >= 0."
            }
            (Self::Malformed | Self::Unconvertible, "minLength") => {
                "sh:minLength value must be a literal value with an integer."
            }
            (Self::Negative, "minLength") => "sh:minLength value must be a positive integer.",
            (Self::Malformed | Self::Unconvertible, "maxLength") => {
                "sh:maxLength value must be a literal value with an integer."
            }
            (Self::Negative, "maxLength") => "sh:maxLength value must be a positive integer.",
            (_, "qualifiedMinCount") => {
                "QualifiedMinCountConstraintComponent sh:qualifiedMinCount must be a Literal with Int."
            }
            (_, "qualifiedMaxCount") => {
                "QualifiedMaxCountConstraintComponent sh:qualifiedMaxCount must be a Literal with Int."
            }
            _ => unreachable!("only integer constraint parameters use this parser"),
        };
        Error::ConstraintLoad { message, link }
    }
}

fn integer_lexical_with_policy(text: &str, digits: DecimalDigitPolicy) -> Option<BigInt> {
    // RDFLib uses Python int for these literals: decimal digits may be Unicode,
    // with one underscore between digits. BigInt's own parser is more lenient
    // about underscores, so validate and normalize before parsing its value.
    let mut chars = text.trim().chars().peekable();
    let mut normalized = String::with_capacity(text.len());
    if chars.peek().is_some_and(|ch| matches!(ch, '+' | '-')) {
        normalized.push(chars.next()?);
    }
    let mut after_digit = false;
    for ch in chars {
        if ch == '_' {
            if !after_digit {
                return None;
            }
            after_digit = false;
        } else {
            normalized.push(char::from(b'0' + digits.decimal(ch)?));
            after_digit = true;
        }
    }
    if !after_digit {
        return None;
    }
    normalized.parse().ok()
}

pub(crate) fn decimal_digit(ch: char) -> Option<u8> {
    if ch.is_ascii_digit() {
        return Some(ch as u8 - b'0');
    }
    static DIGITS: OnceLock<ClassUnicode> = OnceLock::new();
    let digits = DIGITS.get_or_init(|| {
        let hir = regex_syntax::Parser::new()
            .parse(r"\p{Nd}")
            .expect("Unicode decimal-digit class is valid");
        let HirKind::Class(Class::Unicode(class)) = hir.kind() else {
            unreachable!("decimal digits form a Unicode class");
        };
        class.clone()
    });
    let ranges = digits.ranges();
    let range = ranges.get(ranges.partition_point(|range| range.end() < ch))?;
    // Unicode Nd digits occur in consecutive runs of 0 through 9; adjacent
    // digit alphabets may share a range, hence the modulo operation.
    (range.start() <= ch).then(|| ((ch as u32 - range.start() as u32) % 10) as u8)
}

fn string(term: Term, name: &str) -> Result<String> {
    if let Term::Literal(v) = term
        && v.datatype() == iri(XSD, "string").as_ref()
    {
        return Ok(v.value().to_owned());
    }
    Err(Error::Invalid(format!("sh:{name} requires an xsd:string")))
}

fn pattern_text(term: Term) -> Result<String> {
    // Core patterns also accept ordinary language-tagged text. Other string
    // parameter roles retain their existing independent contracts.
    match term {
        Term::Literal(value) if value.language().is_some() => Ok(value.value().to_owned()),
        value => string(value, "pattern"),
    }
}

fn expression(text: &str) -> Result<Box<PreparedSparqlQuery>> {
    Ok(Box::new(
        SparqlEvaluator::new()
            .parse_query(&format!("SELECT ?value ?other ({text} AS ?ok) WHERE {{}}"))
            .map_err(|e| Error::Invalid(format!("Constraint expression: {e}")))?,
    ))
}

pub(crate) fn shape_references(
    store: &(impl GraphRead + ?Sized),
    advanced: bool,
    conditional_shapes: bool,
) -> Result<HashSet<Term>> {
    let mut result = HashSet::new();
    for name in [
        "property",
        "condition",
        "node",
        "not",
        "qualifiedValueShape",
        "memberShape",
        "and",
        "or",
        "xone",
    ] {
        if name == "condition" && !advanced {
            continue;
        }
        for node in subjects(store, &iri(SH, name), None)? {
            // Core conditions are shape resources; AF rule conditions retain
            // their separate single-shape or shape-list syntax.
            if name == "condition"
                && conditional_shapes
                && subjects(store, &iri(SH, "rule"), Some(&node))?.is_empty()
            {
                continue;
            }
            for target in values(store, &node, name)? {
                if ["and", "or", "xone"].contains(&name)
                    || (name == "condition"
                        && (target == Term::from(iri(RDF, "nil"))
                            || !objects(store, &target, &iri(RDF, "first"))?.is_empty()))
                {
                    result.extend(rdf_list(store, &target).declared_in(DeclarationKind::Shape)?);
                } else {
                    result.insert(target);
                }
            }
        }
    }
    Ok(result)
}

/// Read Core parameter values without compiling queries or resolving shape indexes.
pub(crate) fn read(
    store: &(impl GraphRead + ?Sized),
    node: &Term,
    property: bool,
    digits: DecimalDigitPolicy,
) -> Result<Vec<crate::model::Component<Term>>> {
    use crate::model::{Component as C, LanguageTag, ShaclPath};
    use crate::structural::named_role;
    let mut result = Vec::new();
    for value in values(store, node, "uniqueValuesFor")? {
        result.push(C::UniqueValuesFor(type_parameters::named_values(
            store,
            value,
            "sh:uniqueValuesFor",
        )?));
    }
    for value in values(store, node, "memberShape")? {
        subject(&value)?;
        result.push(C::MemberShape(value));
    }
    for name in ["minListLength", "maxListLength"] {
        if let Some(value) = one(store, node, name)? {
            result.push(if name == "minListLength" {
                C::MinListLength(value)
            } else {
                C::MaxListLength(value)
            });
        }
    }
    if one(store, node, "uniqueMembers")?.is_some() {
        result.push(C::UniqueMembers(boolean(store, node, "uniqueMembers")?));
    }
    for name in ["minCount", "maxCount"] {
        if let Some(value) = one(store, node, name)? {
            if !property {
                return Err(property_only(name));
            }
            result.push(if name == "minCount" {
                C::MinCount(value)
            } else {
                C::MaxCount(value)
            });
        }
    }
    result.extend(
        values(store, node, "hasValue")?
            .into_iter()
            .map(C::HasValue),
    );
    for value in values(store, node, "class")? {
        result.push(C::Class(type_parameters::named_values(
            store, value, "sh:class",
        )?));
    }
    if let Some(value) = one(store, node, "datatype")? {
        result.push(C::Datatype(type_parameters::named_values(
            store,
            value,
            "sh:datatype",
        )?));
    }
    if let Some(value) = one(store, node, "nodeKind")? {
        result.push(C::NodeKind(type_parameters::node_kinds(store, value)?));
    }
    for name in [
        "minExclusive",
        "minInclusive",
        "maxExclusive",
        "maxInclusive",
    ] {
        if let Some(value) = one(store, node, name)? {
            if !matches!(value, Term::Literal(_)) {
                return Err(Error::Invalid(format!("sh:{name} requires a literal")));
            }
            result.push(match name {
                "minExclusive" => C::MinExclusive(value),
                "minInclusive" => C::MinInclusive(value),
                "maxExclusive" => C::MaxExclusive(value),
                "maxInclusive" => C::MaxInclusive(value),
                _ => unreachable!(),
            });
        }
    }
    for name in ["minLength", "maxLength"] {
        if let Some(value) = one(store, node, name)? {
            result.push(if name == "minLength" {
                C::MinLength(value)
            } else {
                C::MaxLength(value)
            });
        }
    }
    let flags = one(store, node, "flags")?;
    if let Some(value) = &flags {
        string(value.clone(), "flags")?;
    }
    for pattern in values(store, node, "pattern")? {
        let Term::Literal(pattern) = pattern else {
            return Err(Error::Invalid("sh:pattern requires a literal".into()));
        };
        result.push(C::Pattern {
            pattern: Term::Literal(pattern),
            flags: flags.clone(),
        });
    }
    if let Some(head) = one(store, node, "languageIn")? {
        result.push(C::LanguageIn(
            rdf_list(store, &head)
                .declared_in(DeclarationKind::General)?
                .into_iter()
                .map(|v| {
                    LanguageTag::try_new(string(v, "languageIn")?)
                        .map_err(|error| Error::Invalid(format!("sh:languageIn: {error}")))
                })
                .collect::<Result<_>>()
                .declared_in(DeclarationKind::General)?,
        ));
    }
    if boolean(store, node, "uniqueLang")? {
        if !property {
            return Err(property_only("uniqueLang"));
        }
        result.push(C::UniqueLang(true));
    }
    if one(store, node, "singleLine")?.is_some() {
        result.push(C::SingleLine(boolean(store, node, "singleLine")?));
    }
    if let Some(head) = one(store, node, "in")? {
        result.push(C::In(membership_list::read(store, &head, digits)?));
    }
    for name in ["equals", "disjoint", "lessThan", "lessThanOrEquals"] {
        for value in values(store, node, name)? {
            if ["lessThan", "lessThanOrEquals"].contains(&name) && !property {
                return Err(property_only(name));
            }
            let path = if ["equals", "disjoint"].contains(&name) {
                Path::read(store, &value)?
            } else {
                ShaclPath::Predicate(named_role(value, name).declared_in(DeclarationKind::General)?)
            };
            result.push(match name {
                "equals" => C::Equals(path),
                "disjoint" => C::Disjoint(path),
                "lessThan" => C::LessThan(path),
                "lessThanOrEquals" => C::LessThanOrEquals(path),
                _ => unreachable!(),
            });
        }
    }
    result.extend(values(store, node, "node")?.into_iter().map(C::Node));
    for name in ["not", "and", "or", "xone"] {
        for value in values(store, node, name)? {
            result.push(match name {
                "not" => C::Not(value),
                "and" => C::And(rdf_list(store, &value).declared_in(DeclarationKind::Shape)?),
                "or" => C::Or(rdf_list(store, &value).declared_in(DeclarationKind::Shape)?),
                "xone" => C::Xone(rdf_list(store, &value).declared_in(DeclarationKind::Shape)?),
                _ => unreachable!(),
            });
        }
    }
    let minimum = one(store, node, "qualifiedMinCount")?;
    let maximum = one(store, node, "qualifiedMaxCount")?;
    let disjoint = boolean(store, node, "qualifiedValueShapesDisjoint")?;
    let qualified = values(store, node, "qualifiedValueShape")?;
    if !property && !qualified.is_empty() {
        // pySHACL 0.40.2 raises a ConstraintLoadWarning before reading any
        // qualified parameter and skips the component on a node shape.
    } else if let Some(value) = one(store, node, "qualifiedValueShape")? {
        result.push(C::QualifiedValueShape {
            shape: value,
            min_count: minimum,
            max_count: maximum,
            disjoint,
        });
    } else {
        // These parameters do not activate a constraint by themselves, but
        // malformed integer declarations still fail under the existing contract.
        for (value, name) in [
            (minimum, "qualifiedMinCount"),
            (maximum, "qualifiedMaxCount"),
        ] {
            if let Some(value) = value {
                integer_with_policy(value, name, digits)?;
            }
        }
    }
    let ignored = one(store, node, "ignoredProperties")?;
    let closed = one(store, node, "closed")?;
    if ignored.is_some() && closed.is_none() {
        return Err(Error::ConstraintLoad {
            message: "ClosedConstraintComponent: You can only use sh:ignoredProperties on a \
                      Closed Shape (sh:closed).",
            link: "https://www.w3.org/TR/shacl/#ClosedConstraintComponent",
        });
    }
    let ignored_properties = ignored
        .map(|head| rdf_list(store, &head))
        .transpose()?
        .unwrap_or_default()
        .into_iter()
        .map(|v| named_role(v, "sh:ignoredProperties"))
        .collect::<Result<_>>()?;
    let is_closed = boolean(store, node, "closed")?;
    if closed.is_some() {
        result.push(C::Closed {
            closedness: crate::model::Closedness::from_boolean(is_closed),
            ignored_properties,
        });
    }
    Ok(result)
}

/// pySHACL 0.40.2's load error for a property-only component on a node shape.
fn property_only(name: &str) -> Error {
    let (message, link) = match name {
        "minCount" => (
            "MinCountConstraintComponent can only be present on a PropertyShape, not a NodeShape.",
            "https://www.w3.org/TR/shacl/#MinCountConstraintComponent",
        ),
        "maxCount" => (
            "MaxCountConstraintComponent can only be present on a PropertyShape, not a NodeShape.",
            "https://www.w3.org/TR/shacl/#MaxCountConstraintComponent",
        ),
        "uniqueLang" => (
            "UniqueLangConstraintComponent can only be present on a PropertyShape, not a \
             NodeShape.",
            "https://www.w3.org/TR/shacl/#UniqueLangConstraintComponent",
        ),
        "lessThan" => (
            "LessThanConstraintComponent can only be present on a PropertyShape, not a NodeShape.",
            "https://www.w3.org/TR/shacl/#LessThanConstraintComponent",
        ),
        "lessThanOrEquals" => (
            "LessThanOrEqualsConstraintComponent can only be present on a PropertyShape, not a \
             NodeShape.",
            "https://www.w3.org/TR/shacl/#LessThanOrEqualsConstraintComponent",
        ),
        _ => unreachable!("{name} is not a property-only component"),
    };
    Error::ConstraintLoad { message, link }
}

/// Lower an owned Core declaration; source lookups are only for cross-shape relationships.
pub(crate) fn lower_one(
    store: &(impl GraphRead + ?Sized),
    node: &Term,
    property: bool,
    references: &ShapeReferences<'_>,
    declaration: crate::model::Component<Term>,
    digits: DecimalDigitPolicy,
    regex: Option<(
        &std::sync::Arc<crate::RegexPolicy>,
        &dyn crate::RegexLexicalResolver,
    )>,
) -> Result<Option<Constraint>> {
    use crate::model::{Component as C, ShaclPath};
    // `None` drops the constraint: use_shapes leaves out every shape it references.
    let logical = |kind, values: Vec<Term>| -> Result<Option<Constraint>> {
        let mut shapes = Vec::with_capacity(values.len());
        for value in &values {
            shapes.extend(references.resolve(value)?);
        }
        Ok((values.is_empty() || !shapes.is_empty())
            .then_some(Constraint::Logical { kind, shapes }))
    };
    let range = |value: Term, component, operator| -> Result<Constraint> {
        Ok(Constraint::Range {
            bound: value.clone(),
            operator: crate::ComparisonOperator::parse(operator),
            component,
            query: expression(&format!("?value {operator} {value}"))?,
        })
    };
    let pair = |path: ShaclPath, kind, operator: Option<&str>| -> Result<Constraint> {
        let ordering = if let Some(operator) = operator {
            let ShaclPath::Predicate(predicate) = &path else {
                return Err(Error::Invalid(
                    "Ordering pair constraints require a predicate IRI".into(),
                ));
            };
            if !property {
                return Err(Error::Invalid(
                    "Comparison requires a property shape".into(),
                ));
            }
            Some(PairOrdering::new(predicate.clone(), operator)?)
        } else {
            None
        };
        Ok(Constraint::Pair {
            kind,
            path: path.into(),
            ordering,
        })
    };
    Ok(Some(match declaration {
        C::MemberShape(value) => {
            return Ok(references.resolve(&value)?.map(Constraint::MemberShape));
        }
        C::MinListLength(value) => Constraint::ListLength {
            minimum: true,
            count: IntegerParameter::list(value, "minListLength")?,
        },
        C::MaxListLength(value) => Constraint::ListLength {
            minimum: false,
            count: IntegerParameter::list(value, "maxListLength")?,
        },
        C::UniqueMembers(unique) => Constraint::UniqueMembers(unique),
        C::MinCount(value) => Constraint::Count {
            minimum: true,
            count: integer_with_policy(value, "minCount", digits)?,
        },
        C::MaxCount(value) => Constraint::Count {
            minimum: false,
            count: integer_with_policy(value, "maxCount", digits)?,
        },
        C::MinLength(value) => Constraint::Length {
            minimum: true,
            count: integer_with_policy(value, "minLength", digits)?,
        },
        C::MaxLength(value) => Constraint::Length {
            minimum: false,
            count: integer_with_policy(value, "maxLength", digits)?,
        },
        C::HasValue(value) => Constraint::HasValue(value),
        C::Class(value) => Constraint::Class(match value {
            NamedOrList::One(value) => NamedOrList::One(value.into()),
            NamedOrList::List(values) => {
                NamedOrList::List(values.into_iter().map(Into::into).collect())
            }
        }),
        C::Datatype(value) => Constraint::Datatype(value),
        C::NodeKind(kind) => Constraint::NodeKind(kind),
        C::MinExclusive(value) => range(value, "MinExclusiveConstraintComponent", ">")?,
        C::MinInclusive(value) => range(value, "MinInclusiveConstraintComponent", ">=")?,
        C::MaxExclusive(value) => range(value, "MaxExclusiveConstraintComponent", "<")?,
        C::MaxInclusive(value) => range(value, "MaxInclusiveConstraintComponent", "<=")?,
        C::Pattern { pattern, flags } => {
            let pattern = pattern_text(pattern)?;
            let flags = flags
                .map(|value| string(value, "flags"))
                .transpose()?
                .unwrap_or_default();
            Constraint::Pattern(match regex {
                Some((policy, lexical)) => crate::pattern::Pattern::compile_host(
                    &pattern,
                    &flags,
                    policy.clone(),
                    lexical,
                )?,
                None => crate::pattern::Pattern::compile(&pattern, &flags)?,
            })
        }
        C::LanguageIn(values) => Constraint::LanguageIn(
            values
                .into_iter()
                .map(|v| v.as_str().to_ascii_lowercase())
                .collect(),
        ),
        C::UniqueValuesFor(properties) => {
            let mut properties = match properties {
                NamedOrList::One(property) => vec![property],
                NamedOrList::List(properties) => properties,
            };
            properties.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            properties.dedup();
            Constraint::UniqueValuesFor(properties)
        }
        C::UniqueLang(true) => Constraint::UniqueLang,
        C::UniqueLang(false) => return Ok(None),
        C::SingleLine(true) => Constraint::SingleLine,
        C::SingleLine(false) => return Ok(None),
        C::In(values) => Constraint::In(values.into_iter().collect()),
        C::Equals(path) => pair(path, "EqualsConstraintComponent", None)?,
        C::Disjoint(path) => pair(path, "DisjointConstraintComponent", None)?,
        C::LessThan(path) => pair(path, "LessThanConstraintComponent", Some("<"))?,
        C::LessThanOrEquals(path) => pair(path, "LessThanOrEqualsConstraintComponent", Some("<="))?,
        C::Node(value) => return Ok(references.resolve(&value)?.map(Constraint::Node)),
        C::Not(value) => return logical("NotConstraintComponent", vec![value]),
        C::And(values) => return logical("AndConstraintComponent", values),
        C::Or(values) => return logical("OrConstraintComponent", values),
        C::Xone(values) => return logical("XoneConstraintComponent", values),
        C::QualifiedValueShape {
            shape,
            min_count,
            max_count,
            disjoint,
        } => {
            let Some(target) = references.resolve(&shape)? else {
                return Ok(None);
            };
            let mut siblings = HashSet::new();
            if disjoint {
                for parent in subjects(store, &iri(SH, "property"), Some(node))? {
                    for sibling in values(store, &parent, "property")? {
                        for qualified in values(store, &sibling, "qualifiedValueShape")? {
                            if qualified != shape {
                                siblings.extend(references.resolve(&qualified)?);
                            }
                        }
                    }
                }
            }
            Constraint::Qualified {
                shape: target,
                minimum: min_count
                    .map(|v| integer_with_policy(v, "qualifiedMinCount", digits))
                    .transpose()?,
                maximum: max_count
                    .map(|v| integer_with_policy(v, "qualifiedMaxCount", digits))
                    .transpose()?,
                disjoint,
                siblings: siblings.into_iter().collect(),
            }
        }
        C::Closed {
            closedness,
            ignored_properties,
        } => {
            if closedness == crate::model::Closedness::ByTypes {
                return Err(Error::Unsupported("sh:closed sh:ByTypes".into()));
            }
            if !closedness.is_closed() {
                return Ok(None);
            }
            let mut allowed: HashSet<_> = ignored_properties.into_iter().collect();
            for property in values(store, node, "property")? {
                if references.skips(&property) {
                    continue;
                }
                if let Some(Term::NamedNode(path)) = one(store, &property, "path")? {
                    allowed.insert(path);
                }
            }
            Constraint::Closed(allowed)
        }
        C::SubsetOf(_)
        | C::SomeValue(_)
        | C::ReifierShape { .. }
        | C::RootClass(_)
        | C::NodeByExpression(_) => {
            return Err(Error::Unsupported("SHACL 1.2 constraint execution".into()));
        }
        C::Sparql(_) | C::Expression(_) | C::Custom(_) => {
            return Err(Error::Invalid(
                "Advanced declaration requires the SPARQL/AF lowering context".into(),
            ));
        }
    }))
}

/// Ordering-only state; equality and disjointness need no query or predicate.
pub(crate) struct PairOrdering {
    pub(crate) predicate: NamedNode,
    pub(crate) operator: crate::ComparisonOperator,
    pub(crate) query: Box<PreparedSparqlQuery>,
}
impl PairOrdering {
    fn new(predicate: NamedNode, operator: &str) -> Result<Self> {
        Ok(Self {
            predicate,
            operator: crate::ComparisonOperator::parse(operator),
            query: expression(&format!("?value {operator} ?other"))?,
        })
    }
}

#[cfg(test)]
mod integer_tests {
    use super::*;

    #[test]
    fn invalid_integer_parameters_return_errors_without_panicking() {
        for lexical in ["no", "²", "١٢x", "1.0"] {
            let term = Literal::new_typed_literal(lexical, iri(XSD, "integer"));
            assert!(integer(term.into(), "minCount").is_err());
        }
    }
}
