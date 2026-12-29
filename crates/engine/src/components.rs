use std::collections::HashSet;

use crate::model;
use oxigraph::model::*;

use crate::constraints::{Constraint, named};
use crate::graph::*;
use crate::path::Path;
use crate::{Error, GraphRead, Result};

#[cfg(test)]
#[path = "components_tests.rs"]
mod tests;

pub(crate) struct Parameter {
    pub declaration: model::Parameter<Term>,
    variable: Variable,
}

pub(crate) struct Component {
    pub node: NamedNode,
    pub parameters: Vec<Parameter>,
    /// Whether an extension host evaluates this component wherever it is used: it declares no
    /// validator (it is implemented in Python), or none in SPARQL but one in JavaScript.
    pub host_evaluated: bool,
    /// Whether the reference refuses this declaration, used or not: beside a validator in
    /// JavaScript there is one that is in no language at all.
    pub mixed_validators: bool,
    /// The roles with a validator in JavaScript.
    script_roles: Vec<&'static str>,
    node_validator: Option<Term>,
    property_validator: Option<Term>,
    validator: Option<Term>,
}

/// The language a validator is written in, read as the reference does.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Language {
    Sparql,
    JavaScript,
    None,
}

impl Language {
    fn of(graph: &(impl GraphRead + ?Sized), validator: &Term) -> Result<Self> {
        let types = objects(graph, validator, &iri(RDF, "type"))?;
        let typed = |name| types.contains(&iri(SH, name).into());
        let has = |name| values(graph, validator, name).map(|found| !found.is_empty());
        Ok(
            if typed("SPARQLAskValidator") || typed("SPARQLSelectValidator") {
                Self::Sparql
            } else if typed("JSValidator") {
                Self::JavaScript
            } else if has("ask")? || has("select")? {
                Self::Sparql
            } else if has("jsFunctionName")? {
                Self::JavaScript
            } else {
                Self::None
            },
        )
    }
}

impl Component {
    pub fn discover(graph: &(impl GraphRead + ?Sized)) -> Result<Vec<Self>> {
        let mut result = Vec::new();
        for node in instances(graph, &iri(SH, "ConstraintComponent").into())? {
            // Built-in declarations are vocabulary metadata. Their constraints
            // are compiled by the native Core/AF implementation, not registered
            // a second time as custom components requiring a SPARQL validator.
            const BUILTIN: &[&str] = &[
                "AndConstraintComponent",
                "ClassConstraintComponent",
                "ClosedConstraintComponent",
                "DatatypeConstraintComponent",
                "DisjointConstraintComponent",
                "EqualsConstraintComponent",
                "ExpressionConstraintComponent",
                "HasValueConstraintComponent",
                "InConstraintComponent",
                "LanguageInConstraintComponent",
                "LessThanConstraintComponent",
                "LessThanOrEqualsConstraintComponent",
                "MaxCountConstraintComponent",
                "MaxExclusiveConstraintComponent",
                "MaxInclusiveConstraintComponent",
                "MaxLengthConstraintComponent",
                "MinCountConstraintComponent",
                "MinExclusiveConstraintComponent",
                "MinInclusiveConstraintComponent",
                "MinLengthConstraintComponent",
                "NodeConstraintComponent",
                "NodeKindConstraintComponent",
                "NotConstraintComponent",
                "OrConstraintComponent",
                "PatternConstraintComponent",
                "SingleLineConstraintComponent",
                "MemberShapeConstraintComponent",
                "MinListLengthConstraintComponent",
                "MaxListLengthConstraintComponent",
                "UniqueMembersConstraintComponent",
                "PropertyConstraintComponent",
                "QualifiedMaxCountConstraintComponent",
                "QualifiedMinCountConstraintComponent",
                "QualifiedValueShapeConstraintComponent",
                "SPARQLConstraintComponent",
                "UniqueLangConstraintComponent",
                "UniqueValuesForConstraintComponent",
                "XoneConstraintComponent",
                "sourceConstraintComponent",
            ];
            if matches!(&node, Term::NamedNode(n) if n.as_str().strip_prefix(SH).is_some_and(|name| BUILTIN.contains(&name)))
            {
                continue;
            }
            let mut parameters = Vec::new();
            let mut names = HashSet::new();
            for parameter in values(graph, &node, "parameter")? {
                let path = named(
                    one(graph, &parameter, "path")?
                        .ok_or_else(|| Error::Invalid("Parameter needs sh:path".into()))?,
                    "Parameter sh:path",
                )?;
                let name = path.as_str().rsplit(['#', '/']).next().unwrap_or("");
                let variable = Variable::new(name)
                    .map_err(|e| Error::Invalid(format!("Invalid parameter name: {e}")))?;
                if [
                    "this",
                    "value",
                    "path",
                    "PATH",
                    "currentShape",
                    "shapesGraph",
                ]
                .contains(&name)
                    || !names.insert(variable.clone())
                {
                    return Err(Error::Invalid(format!(
                        "Invalid or duplicate parameter name {name}"
                    )));
                }
                let mut declaration = model::Parameter::new(
                    parameter.clone(),
                    crate::structural::named_role(path.into(), "Parameter path")?,
                );
                declaration.optional = boolean(graph, &parameter, "optional")?;
                parameters.push(Parameter {
                    declaration,
                    variable,
                });
            }
            if parameters.is_empty() || parameters.iter().all(|p| p.declaration.optional) {
                return Err(Error::Invalid(
                    "Constraint component needs a required parameter".into(),
                ));
            }
            let mut languages = HashSet::new();
            let mut script_roles = Vec::new();
            let mut select = |role, query| {
                let mut found = HashSet::new();
                let validator = Self::validator(graph, &node, role, query, &mut found)?;
                if found.contains(&Language::JavaScript) {
                    script_roles.push(role);
                }
                languages.extend(found);
                Result::Ok(validator)
            };
            let node_validator = select("nodeValidator", "select")?;
            let property_validator = select("propertyValidator", "select")?;
            let validator = select("validator", "ask")?;
            let script = !script_roles.is_empty();
            result.push(Self {
                node: named(node, "Constraint component")?,
                parameters,
                host_evaluated: languages.is_empty()
                    || script && !languages.contains(&Language::Sparql),
                mixed_validators: script && languages.contains(&Language::None),
                script_roles,
                node_validator,
                property_validator,
                validator,
            });
        }
        Ok(result)
    }

    pub fn read_application(
        &self,
        graph: &(impl GraphRead + ?Sized),
        shape: &Term,
    ) -> Result<Option<model::CustomConstraint<Term>>> {
        let mut parameters = Vec::new();
        for parameter in &self.parameters {
            let p = &parameter.declaration;
            let values = objects(graph, shape, &p.path.clone())?;
            if values.is_empty() && !p.optional {
                return Ok(None);
            }
            parameters.push(model::ParameterValues {
                path: p.path.clone(),
                values,
            });
        }
        Ok(Some(model::CustomConstraint {
            component: crate::structural::named_role(
                self.node.clone().into(),
                "Constraint component",
            )?,
            parameters,
        }))
    }

    /// The constraints of one use of this component, or `None` when it has no
    /// validator for this kind of shape.
    pub fn lower(
        &self,
        graph: &(impl GraphRead + ?Sized),
        application: model::CustomConstraint<Term>,
        path: Option<&Path>,
        namespaces: &[(String, String)],
    ) -> Result<Option<Vec<Constraint>>> {
        let mut combinations = vec![Vec::new()];
        for parameter in &self.parameters {
            let values = &application
                .parameters
                .iter()
                .find(|p| p.path == parameter.declaration.path)
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "Missing parameter binding {}",
                        parameter.declaration.path
                    ))
                })?
                .values;
            if values.is_empty() {
                if parameter.declaration.optional {
                    continue;
                }
                return Err(Error::Invalid(
                    "Active constraint component requires its parameter values".into(),
                ));
            }
            let mut next = Vec::new();
            for combination in combinations {
                for value in values {
                    let mut bindings = combination.clone();
                    bindings.push((parameter.variable.clone(), value.clone()));
                    next.push(bindings);
                }
            }
            combinations = next;
        }
        if self.host_evaluated {
            // An extension host evaluates this component (ADR 0009 amendment).
            return Ok(Some(Vec::new()));
        }
        let Some((validator, ask)) = self.selected_validator(path.is_some()) else {
            // SHACL 1.0, section 6.2.3: "a SHACL-SPARQL processor ignores the constraint".
            return Ok(None);
        };
        // Resolve only the active validator role. Unused validator resources
        // may be incomplete metadata and must not activate query parsing.
        let mut declaration = crate::structural::validator(graph, validator, ask)?;
        if declaration.messages.is_empty() {
            let component = self.node.clone().into();
            // No syntax rule covers these, so another term than a literal is skipped.
            declaration.messages = values(graph, &component, "message")?;
            declaration
                .messages
                .retain(|message| matches!(message, Term::Literal(_)));
        }
        let deactivated = boolean(graph, validator, "deactivated")?;
        combinations
            .iter()
            .map(|bindings| {
                crate::sparql::lower_validator(
                    graph,
                    declaration.clone(),
                    path,
                    bindings,
                    deactivated,
                    Some(self.node.clone()),
                    namespaces,
                )
                .map(|query| Constraint::Sparql(Box::new(query)))
            })
            .collect::<Result<_>>()
            .map(Some)
    }

    /// The validator of a role that is used, never one in JavaScript, and the languages of all.
    ///
    /// SHACL 1.0, section 6.2.3, leaves the choice between several open. The one with the
    /// `query` of its role goes first. Among those the text decides, because the names of blank
    /// nodes differ between two readings of a file.
    fn validator(
        graph: &(impl GraphRead + ?Sized),
        component: &Term,
        role: &str,
        query: &str,
        languages: &mut HashSet<Language>,
    ) -> Result<Option<Term>> {
        let mut first = None;
        for validator in values(graph, component, role)? {
            let language = Language::of(graph, &validator)?;
            languages.insert(language);
            if language == Language::JavaScript {
                continue;
            }
            let texts = values(graph, &validator, query)?;
            let text = texts.iter().map(ToString::to_string).min();
            let rank = (text.is_none(), text, validator.to_string());
            if first.as_ref().is_none_or(|(least, _)| rank < *least) {
                first = Some((rank, validator));
            }
        }
        Ok(first.map(|(_, validator)| validator))
    }

    /// Whether the only suitable validator for a kind of shape is one in JavaScript, although
    /// the component has one in SPARQL for the other kind.
    pub(crate) fn needs_javascript(&self, property: bool) -> bool {
        let role = if property {
            "propertyValidator"
        } else {
            "nodeValidator"
        };
        !self.host_evaluated
            && self.selected_validator(property).is_none()
            && self
                .script_roles
                .iter()
                .any(|r| [role, "validator"].contains(r))
    }

    /// The validator a shape applies: its role validator, else `sh:validator`
    /// (an ASK validator). One in JavaScript is not suitable, so it hides no ASK validator.
    fn selected_validator(&self, property: bool) -> Option<(&Term, bool)> {
        let role = if property {
            self.property_validator.as_ref()
        } else {
            self.node_validator.as_ref()
        };
        role.map(|validator| (validator, false))
            .or_else(|| self.validator.as_ref().map(|validator| (validator, true)))
    }
}
