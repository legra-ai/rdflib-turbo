//! Drop-in handling of the `sh:` vocabulary in a shapes graph.
//!
//! The reference validator (pyshacl) only looks up the terms it executes and
//! treats every other `sh:` predicate or type as an annotation. This program
//! does the same, so newer or misspelled SHACL vocabulary never refuses a
//! shapes graph the reference validates. The exceptions are features the
//! reference executes in Python (SHACL-JS and bare SHACL functions): a program
//! using them validates only with an extension host, never silently without.
//! A declaration that nothing uses, as a vocabulary has many, needs no host.
use oxigraph::model::*;

use crate::components::Component;
use crate::graph::*;
use crate::{GraphRead, Result};

#[cfg(test)]
#[path = "vocabulary_tests.rs"]
mod tests;

/// The first vocabulary, apart from the constraints of single shapes, that only an extension
/// host can run. Every other `sh:` term is ignored as the reference does.
pub(crate) fn extension_requirement(
    store: &(impl GraphRead + ?Sized),
    components: &[Component],
    advanced: bool,
) -> Result<Option<String>> {
    if let Some(component) = components.iter().find(|c| c.mixed_validators) {
        return Ok(Some(format!("validators of {}", component.node)));
    }
    let of_type = |name| subjects(store, &iri(RDF, "type"), Some(&iri(SH, name).into()));
    if advanced {
        // The reference fails on each of these, also when no shape uses it.
        if !of_type("SHACLFunction")?.is_empty() {
            return Ok(Some("sh:SHACLFunction".into()));
        }
        for quad in store.matching_quads(
            None,
            Some(iri(SH, "rule").as_ref().into()),
            None,
            Some(GraphNameRef::DefaultGraph),
        ) {
            let rule = quad?.object;
            if objects(store, &rule, &iri(RDF, "type"))?.contains(&iri(SH, "JSRule").into())
                || !values(store, &rule, "jsFunctionName")?.is_empty()
            {
                return Ok(Some("sh:JSRule".into()));
            }
        }
    }
    let native = of_type("SPARQLFunction")?;
    let functions: Vec<_> = of_type("JSFunction")?
        .into_iter()
        .filter(|function| !native.contains(function))
        .collect();
    if functions.is_empty() {
        return Ok(None);
    }
    // Every query and expression of a program is in its shapes graph, wherever it is used. So
    // the whole graph is searched, not a list of the places that can hold a call.
    for quad in store.matching_quads(None, None, None, Some(GraphNameRef::DefaultGraph)) {
        let quad = quad?;
        for function in &functions {
            if quad.predicate == *function || mentions(&quad.object, function) {
                return Ok(Some(format!("sh:JSFunction {function}")));
            }
        }
    }
    Ok(None)
}

/// Whether an object names `function`, or can be a query that calls it.
fn mentions(object: &Term, function: &Term) -> bool {
    match (object, function) {
        (Term::Literal(text), Term::NamedNode(function)) => {
            may_call(text.value(), function.as_str())
        }
        (Term::NamedNode(_) | Term::BlankNode(_), _) => object == function,
        (Term::Literal(_), _) => false,
        // A triple term.
        _ => object.to_string().contains(&function.to_string()),
    }
}

/// Whether `text`, read as SPARQL, may call the function `iri`. It may say yes for a text that
/// does not, but never no for one that does: the namespaces of prefixes are not looked up, and
/// escaped characters and relative names count as a call.
fn may_call(text: &str, iri: &str) -> bool {
    if text.contains(iri) || text.contains("\\u") || text.contains("\\U") {
        return true;
    }
    // A name in `<...>` without a scheme, or with steps like `../`. A name has no space or
    // quote, so the text between two comparisons is none.
    let relative = |name: &str| {
        !name.contains(|c: char| c.is_whitespace() || "\"{}|^`".contains(c))
            && (name.contains("/.")
                || !name.split_once(':').is_some_and(|(scheme, _)| {
                    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                        && scheme
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                }))
    };
    let called = |rest: &str| after_comments(rest).starts_with('(');
    text.char_indices().any(|(at, character)| match character {
        ':' => {
            let (local, rest) = local_name(&text[at + 1..]);
            iri.ends_with(&local) && called(rest)
        }
        '<' => text[at + 1..]
            .split_once('>')
            .is_some_and(|(name, rest)| relative(name) && called(rest)),
        _ => false,
    })
}

/// The local part at the start of `text`, without its escapes, and what follows it.
fn local_name(text: &str) -> (String, &str) {
    let mut local = String::new();
    let mut characters = text.char_indices();
    while let Some((at, character)) = characters.next() {
        match character {
            '\\' => local.extend(characters.next().map(|(_, escaped)| escaped)),
            '_' | '-' | '.' | ':' | '%' => local.push(character),
            _ if character.is_alphanumeric() || !character.is_ascii() => local.push(character),
            _ => return (local, &text[at..]),
        }
    }
    (local, "")
}

fn after_comments(text: &str) -> &str {
    let mut rest = text.trim_start();
    while let Some(comment) = rest.strip_prefix('#') {
        rest = comment
            .split_once(['\n', '\r'])
            .map_or("", |(_, rest)| rest.trim_start());
    }
    rest
}
