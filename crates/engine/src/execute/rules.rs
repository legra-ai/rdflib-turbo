use super::*;
use crate::literal_facts::LiteralFacts;

/// What one rule gives for its focus nodes.
#[derive(Default)]
struct Additions {
    quads: HashSet<Quad>,
    about_literals: HashSet<GeneralizedTriple>,
}

impl Additions {
    fn insert(&mut self, subject: Term, predicate: NamedNode, object: Term) {
        let subject: NamedOrBlankNode = match subject {
            Term::NamedNode(node) => node.into(),
            Term::BlankNode(node) => node.into(),
            subject @ Term::Literal(_) => {
                self.about_literals.insert(GeneralizedTriple {
                    subject,
                    predicate: predicate.into(),
                    object,
                });
                return;
            }
            // SPARQL gives no statement about a triple term.
            Term::Triple(_) => return,
        };
        self.quads.insert(Quad::new(
            subject,
            predicate,
            object,
            GraphName::DefaultGraph,
        ));
    }

    /// SPARQL gives no statement whose predicate isn't an IRI.
    fn insert_triple(&mut self, triple: GeneralizedTriple) {
        if let Term::NamedNode(predicate) = triple.predicate {
            self.insert(triple.subject, predicate, triple.object);
        }
    }
}

impl CompiledShapes {
    /// Mutates only this explicitly supplied store. Python validates a fresh store
    /// and commits additions to the caller's Graph only after successful execution.
    /// Whether validation needs a mutable working dataset for selected SHACL rules.
    pub fn has_active_rules(&self, options: &Options) -> bool {
        self.execution_order.iter().any(|&index| {
            let shape = &self.shapes[index];
            (options.use_shapes.is_empty() || options.use_shapes.contains(&shape.node))
                && shape.rules.iter().any(|rule| !rule.deactivated)
        })
    }

    pub fn expand_rules(&self, data: &mut Dataset, options: Options) -> Result<Vec<String>> {
        Ok(self.expand_rules_noting(data, options)?.0)
    }

    /// Also return what the rules say about literals, which `data` cannot have.
    pub fn expand_rules_noting(
        &self,
        data: &mut Dataset,
        options: Options,
    ) -> Result<(Vec<String>, Vec<crate::LeftOutFacts>)> {
        let mut facts = LiteralFacts::default();
        let warnings = self.expand_rules_inner(data, &mut facts, options, None)?;
        Ok((warnings, facts.into_left_out()))
    }

    /// Expand rules while retaining only successfully inserted statements.
    pub fn expand_rules_delta(
        &self,
        data: &mut Dataset,
        options: Options,
    ) -> Result<RuleExpansion> {
        let mut graph = Dataset::new();
        let mut facts = LiteralFacts::default();
        let recursion_warnings =
            self.expand_rules_inner(data, &mut facts, options, Some(&mut graph))?;
        Ok(RuleExpansion {
            graph,
            recursion_warnings,
            left_out: facts.into_left_out(),
        })
    }

    pub(super) fn expand_rules_inner(
        &self,
        data: &mut (impl GraphWrite + ?Sized),
        facts: &mut LiteralFacts,
        options: Options,
        mut delta: Option<&mut Dataset>,
    ) -> Result<Vec<String>> {
        if options.max_rule_iterations == 0 {
            return Err(Error::Invalid(
                "max_rule_iterations must be positive".into(),
            ));
        }
        let mut evaluation = Evaluation::new(options.max_validation_depth);
        evaluation.strict_recursion = self.options.conditional_shapes;
        evaluation.allowed_severities = (options.allow_infos, options.allow_warnings);
        evaluation.comparison = options.comparison.clone();
        if self.has_active_rules(&options) {
            self.activate_extensions(&options, &mut evaluation)?;
        }
        for &index in &self.execution_order {
            let shape = &self.shapes[index];
            if !options.use_shapes.is_empty() && !options.use_shapes.contains(&shape.node) {
                continue;
            }
            if shape.rules.is_empty() {
                continue;
            }
            let mut pass = 0;
            loop {
                if pass == options.max_rule_iterations {
                    return Err(Error::Runtime(format!(
                        "Rule iteration limit ({}) exceeded for {}",
                        options.max_rule_iterations, shape.node
                    )));
                }
                pass += 1;
                let mut changed = false;
                for rule in &shape.rules {
                    if rule.deactivated {
                        continue;
                    }
                    let known = facts.with(&*data);
                    let view = UnionGraph::new(&known);
                    let focus =
                        self.selected_focus_nodes(shape, &view, &options, &mut evaluation)?;
                    // Without selected focus nodes the rule is wrong even if it
                    // has no node to apply to, as in pySHACL.
                    if rule.unknown_condition
                        && (options.focus_nodes.is_empty() || !focus.is_empty())
                    {
                        return Err(Error::RuleLoad {
                            message: "A SHACL Rule Condition must be an existing well-formed SHACL Shape.",
                            link: "https://www.w3.org/TR/shacl-af/#condition",
                        });
                    }
                    let functions = self.evaluation_functions(&evaluation);
                    evaluation.functions = functions.clone();
                    let mut additions = Additions::default();
                    for node in focus {
                        let mut condition_results = Results::report();
                        for &condition in &rule.conditions {
                            self.evaluate_batch(
                                condition,
                                std::slice::from_ref(&node),
                                &view,
                                &mut condition_results,
                                &mut evaluation,
                                None,
                                None,
                            )?;
                        }
                        if !condition_results.is_empty() {
                            continue;
                        }
                        if let Some(expressions) = &rule.triple {
                            let mut filter = |i, n: &Term| {
                                let mut results = Results::report();
                                self.evaluate_batch(
                                    i,
                                    std::slice::from_ref(n),
                                    &view,
                                    &mut results,
                                    &mut evaluation,
                                    None,
                                    None,
                                )?;
                                Ok(results.is_empty())
                            };
                            let subjects =
                                expressions[0].evaluate(&node, &view, &functions, &mut filter)?;
                            let predicates =
                                expressions[1].evaluate(&node, &view, &functions, &mut filter)?;
                            let objects =
                                expressions[2].evaluate(&node, &view, &functions, &mut filter)?;
                            for s in subjects {
                                for p in &predicates {
                                    for o in &objects {
                                        let predicate = crate::constraints::named(
                                            p.clone(),
                                            "TripleRule predicate",
                                        )?;
                                        if matches!(s, Term::Triple(_)) {
                                            subject(&s)?;
                                        }
                                        additions.insert(s.clone(), predicate, o.clone());
                                    }
                                }
                            }
                        }
                        if rule.extension {
                            for triple in
                                self.extension_rule(shape, rule, &node, &view, &evaluation)?
                            {
                                additions.insert_triple(triple);
                            }
                        }
                        for query in &rule.queries {
                            let triples = query
                                .prepare(&functions)
                                .on_queryable_dataset(&view)
                                .substitute_variable(Variable::new_unchecked("this"), node.clone())
                                .construct()?;
                            for triple in triples {
                                additions.insert_triple(triple?);
                            }
                        }
                    }
                    // All focus nodes of a rule see the same phase; subsequent
                    // rules see the complete batch of additions.
                    let mut rule_changed = false;
                    for fact in additions.about_literals {
                        // Inference can have given it too, and then the graph already has it.
                        let present = data
                            .matching_quads(
                                Some(fact.subject.as_ref()),
                                Some(fact.predicate.as_ref()),
                                Some(fact.object.as_ref()),
                                None,
                            )
                            .next()
                            .transpose()?
                            .is_some();
                        if !present {
                            rule_changed |= facts.insert(&shape.node, &rule.node, fact);
                        }
                    }
                    for quad in additions.quads {
                        let present = data
                            .matching_quads(
                                Some(quad.subject.as_ref().into()),
                                Some(quad.predicate.as_ref().into()),
                                Some(quad.object.as_ref()),
                                None,
                            )
                            .next()
                            .transpose()?
                            .is_some();
                        if !present && data.insert_quad(quad.as_ref())? {
                            rule_changed = true;
                            if let Some(delta) = delta.as_deref_mut() {
                                delta.insert(&quad);
                            }
                        }
                    }
                    if rule_changed {
                        changed = true;
                        evaluation.clear_traversals();
                        if let Some(active) = &evaluation.extensions {
                            active.host().data_changed();
                        }
                    }
                }
                if !options.iterate_rules || !changed {
                    break;
                }
            }
        }
        Ok(evaluation.warnings)
    }
}
