//! Equality consequences of what the previous round added.
use datalog_structural_model::{Atom, BuiltinFilter, Literal, Rule, Term as RuleTerm};
use oxigraph::model::*;
use rdf_reasoning::RuleId;

use super::super::delta_rules::{AddedStatements, DeltaRule};
use super::super::{Graph, OWL, Pending};
use super::replacements::{apply, relation};
use crate::{Error, Result};

/// Equality evaluation across the rounds of one call.
pub(in crate::inference) struct Equality {
    predicate: NamedNode,
    /// Reflexivity and term replacement, which every added statement can reach.
    rules: Vec<DeltaRule>,
}

impl Equality {
    pub(in crate::inference) fn try_new() -> Result<Self> {
        let predicate = NamedNode::new_unchecked(format!("{OWL}sameAs"));
        let reflexive = [
            RuleId::EqRefSubject.definition(),
            RuleId::EqRefPredicate.definition(),
            RuleId::EqRefObject.definition(),
        ];
        let [subject, property, object] = &reflexive;
        if subject.body != property.body || subject.body != object.body {
            return Err(shape());
        }
        // bounded: the three replaceable positions plus one reflexivity rule.
        let mut rules = vec![DeltaRule::try_new(
            &[head(subject)?, head(property)?, head(object)?],
            &subject.body,
        )?];
        for id in [RuleId::EqRepS, RuleId::EqRepP, RuleId::EqRepO] {
            let rule = id.definition();
            rules.push(DeltaRule::try_new(
                &[head(&rule)?],
                &Self::effective_body(&rule, id != RuleId::EqRepP)?,
            )?);
        }
        Ok(Self { predicate, rules })
    }

    /// Exclude replacements that conclude their own premise and, for subjects and
    /// objects, those within the equality relation, which `relation` closes.
    fn effective_body(rule: &Rule, relation_excluded: bool) -> Result<Vec<Literal>> {
        let [Literal::Positive(equality), Literal::Positive(statement)] = rule.body.as_slice()
        else {
            return Err(shape());
        };
        let [from, RuleTerm::Constant(same), to] = equality.terms.as_slice() else {
            return Err(shape());
        };
        let [_, predicate, _] = statement.terms.as_slice() else {
            return Err(shape());
        };
        let mut body = rule.body.clone();
        body.push(Literal::Filter(BuiltinFilter::Ne(from.clone(), to.clone())));
        if relation_excluded {
            body.push(Literal::Filter(BuiltinFilter::Ne(
                predicate.clone(),
                RuleTerm::Constant(same.clone()),
            )));
        }
        Ok(body)
    }

    /// Conclude one round; without additions, evaluate the complete graph.
    pub(in crate::inference) fn apply(
        &self,
        data: &impl Graph,
        added: Option<&AddedStatements<'_>>,
        pending: &mut Pending,
    ) -> Result<()> {
        let Some(added) = added else {
            return apply(data, pending);
        };
        if self.extends_relation(data, added)? {
            relation(data, &self.predicate, pending)?;
        }
        for rule in &self.rules {
            rule.apply(data, added, pending)?;
        }
        Ok(())
    }

    /// Whether an added equality can combine with another one. A term equal only
    /// to itself has no symmetric or transitive consequence.
    fn extends_relation(&self, data: &impl Graph, added: &AddedStatements<'_>) -> Result<bool> {
        let predicate = Some(self.predicate.as_ref().into());
        for quad in added.with_predicate(self.predicate.as_ref().into()) {
            let (subject, object) = (quad.subject, quad.object);
            if subject != object {
                return Ok(true);
            }
            for quad in data.quads(Some(subject), predicate, None) {
                if quad?.object.as_ref() != subject {
                    return Ok(true);
                }
            }
            for quad in data.quads(None, predicate, Some(subject)) {
                if quad?.subject.as_ref() != subject {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

fn head(rule: &Rule) -> Result<&Atom> {
    rule.head.as_atom().ok_or_else(shape)
}

fn shape() -> Error {
    Error::Unsupported("Unexpected equality catalogue shape".into())
}
