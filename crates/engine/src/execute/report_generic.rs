//! pySHACL's generic messages for the logical, closed, membership and pair components.

use super::*;

/// Python's `repr(str)`: single quotes unless the text holds only single quotes.
pub(super) struct PythonRepr;

impl PythonRepr {
    pub(super) fn string(text: &str) -> String {
        let quote = if text.contains('\'') && !text.contains('"') {
            '"'
        } else {
            '\''
        };
        let mut out = String::with_capacity(text.len() + 2);
        out.push(quote);
        for c in text.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c if c == quote => {
                    out.push('\\');
                    out.push(c);
                }
                c if Self::printable(c) => out.push(c),
                c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
                c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push_str(&format!("\\U{:08x}", c as u32)),
            }
        }
        out.push(quote);
        out
    }

    /// `repr(list_of_str)`.
    pub(super) fn list(items: &[String]) -> String {
        let quoted: Vec<_> = items.iter().map(|item| Self::string(item)).collect();
        format!("[{}]", quoted.join(", "))
    }

    fn printable(c: char) -> bool {
        // Python's str.isprintable: not Cc, Cf, Zl, Zp or a Zs other than space.
        c == ' '
            || !(c.is_control()
                || c.is_whitespace()
                || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}'))
    }
}

impl CompiledShapes {
    /// The pySHACL message of a component without a native message, if it has one.
    pub(super) fn generic_message(
        &self,
        component: &str,
        violation: &Violation,
        focus: &str,
        display: &crate::display::Display<'_, impl GraphRead + ?Sized, impl GraphRead + ?Sized>,
    ) -> Result<Option<String>> {
        let shape = &self.shapes[violation.shape];
        let value = || match &violation.value {
            Some(value) => violation.data_term(value, crate::ReportTermRole::Value, display),
            None => Ok(focus.to_owned()),
        };
        let message = match component {
            "NotConstraintComponent" => {
                let shapes = self
                    .graph
                    .logical_values(&shape.node, "not")?
                    .iter()
                    .map(|term| display.term(term, true))
                    .collect::<Result<Vec<_>>>()?;
                if shapes.len() == 1 {
                    format!("Node {} must not conform to shape {}", value()?, shapes[0])
                } else {
                    format!(
                        "Node {} must not conform to any shapes in {}",
                        value()?,
                        shapes.join(" , ")
                    )
                }
            }
            "AndConstraintComponent" | "OrConstraintComponent" | "XoneConstraintComponent" => {
                let (name, phrase) = match component {
                    "AndConstraintComponent" => ("and", "all shapes in"),
                    "OrConstraintComponent" => ("or", "one or more shapes in"),
                    _ => ("xone", "exactly one shape in"),
                };
                let lists = self
                    .graph
                    .logical_values(&shape.node, name)?
                    .iter()
                    .map(|head| {
                        Ok(self
                            .rdflib_items(head)?
                            .iter()
                            .map(|member| display.term(member, true))
                            .collect::<Result<Vec<_>>>()?
                            .join(" , "))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let shapes = if lists.len() < 2 {
                    lists.into_iter().next().unwrap_or_default()
                } else {
                    lists
                        .iter()
                        .map(|list| format!("({list})"))
                        .collect::<Vec<_>>()
                        .join(" and ")
                };
                format!("Node {} must conform to {phrase} {shapes}", value()?)
            }
            "ClosedConstraintComponent" => {
                format!("Node {focus} is closed. It cannot have value: {}", value()?)
            }
            "HasValueConstraintComponent" => {
                let mut required = self.shape_terms(&shape.node, "hasValue", display)?;
                required.sort();
                let required = PythonRepr::list(&required);
                match violation.printed_path() {
                    Some(path) => format!(
                        "Node {focus}->{} does not contain a value in the set: {required}",
                        display.term(path, true)?
                    ),
                    None => format!("Node {focus} value is not a in the set of values: {required}"),
                }
            }
            "InConstraintComponent" => {
                let mut allowed = Vec::new();
                for head in values(&self.graph, &shape.node, "in")? {
                    for member in self.rdflib_items(&head)? {
                        allowed.push(display.term(&member, true)?);
                    }
                }
                format!(
                    "Value {} not in list {}",
                    value()?,
                    PythonRepr::list(&allowed)
                )
            }
            "EqualsConstraintComponent" | "DisjointConstraintComponent" => {
                let (name, operator) = if component == "EqualsConstraintComponent" {
                    ("equals", "!=")
                } else {
                    ("disjoint", "==")
                };
                let mut predicates = self.shape_terms(&shape.node, name, display)?;
                predicates.sort();
                format!(
                    "Value of {focus}->{} {operator} {}",
                    predicates.join(", "),
                    value()?
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(message))
    }

    /// RDFLib's ``Graph.items``: members until a missing or falsy ``rdf:rest``,
    /// so a malformed or non-list head yields what RDFLib (and pySHACL) prints.
    fn rdflib_items(&self, head: &Term) -> Result<Vec<Term>> {
        let mut items = Vec::new();
        let mut seen = HashSet::from([head.clone()]);
        let mut node = Some(head.clone());
        while let Some(current) = node.filter(Self::truthy) {
            if matches!(current, Term::Literal(_)) {
                break;
            }
            let first = objects(&self.graph, &current, &iri(RDF, "first"))?;
            items.extend(first.into_iter().next());
            node = objects(&self.graph, &current, &iri(RDF, "rest"))?
                .into_iter()
                .next();
            if let Some(rest) = &node
                && !seen.insert(rest.clone())
            {
                return Err(Error::Invalid(
                    "List contains a recursive rdf:rest reference".to_owned(),
                ));
            }
        }
        Ok(items)
    }

    /// Python truthiness of an RDFLib term: its string form is not empty.
    fn truthy(term: &Term) -> bool {
        match term {
            Term::NamedNode(node) => !node.as_str().is_empty(),
            Term::BlankNode(node) => !node.as_str().is_empty(),
            Term::Literal(literal) => !literal.value().is_empty(),
            #[allow(unreachable_patterns)]
            _ => true,
        }
    }

    fn shape_terms(
        &self,
        node: &Term,
        name: &str,
        display: &crate::display::Display<'_, impl GraphRead + ?Sized, impl GraphRead + ?Sized>,
    ) -> Result<Vec<String>> {
        values(&self.graph, node, name)?
            .iter()
            .map(|term| display.term(term, true))
            .collect()
    }
}
