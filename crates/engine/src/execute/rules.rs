use super::*;
use crate::compile::Rule;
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

/// Insert a statement that no graph of `data` has yet, and say whether it was new.
fn insert_new(
    data: &mut (impl GraphWrite + ?Sized),
    quad: Quad,
    delta: &mut Option<&mut Dataset>,
) -> Result<bool> {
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
    if present || !data.insert_quad(quad.as_ref())? {
        return Ok(false);
    }
    if let Some(delta) = delta.as_deref_mut() {
        delta.insert(&quad);
    }
    Ok(true)
}

/// The statements that are in the data only because a callback has added them.
#[derive(Default)]
struct FromHost {
    // bounded: what the callbacks of the caller add themselves.
    statements: HashSet<Quad>,
}

impl FromHost {
    /// Do in `data` what callbacks have done in theirs, and say whether that changed something.
    fn take(
        &mut self,
        host: &crate::Extensions,
        data: &mut (impl GraphWrite + ?Sized),
        delta: &mut Option<&mut Dataset>,
    ) -> Result<bool> {
        let changes = host.take_changes()?;
        let mut changed = false;
        for triple in changes.removed {
            let quad = triple.in_graph(GraphName::DefaultGraph);
            if self.statements.remove(&quad) {
                data.take_back(quad.as_ref())?;
                if let Some(delta) = delta.as_deref_mut() {
                    delta.remove(&quad);
                }
                changed = true;
            }
        }
        for triple in changes.added {
            let quad = triple.in_graph(GraphName::DefaultGraph);
            if insert_new(data, quad.clone(), delta)? {
                self.statements.insert(quad);
                changed = true;
            }
        }
        Ok(changed)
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
        evaluation.functions = self.functions.with_registered(options.registered.as_ref());
        if self.has_active_rules(&options) {
            self.activate_extensions(&options, &mut evaluation)?;
        }
        let mut from_host = FromHost::default();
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
                    let additions = match facts.with(&*data) {
                        None => {
                            self.rule_additions(shape, rule, &*data, &options, &mut evaluation)?
                        }
                        Some(both) => {
                            self.rule_additions(shape, rule, &both, &options, &mut evaluation)?
                        }
                    };
                    // All focus nodes of a rule see the same phase; subsequent
                    // rules see the complete batch of additions.
                    let mut rule_changed = false;
                    let mut unseen_by_host = false;
                    if let Some(active) = &evaluation.extensions
                        && from_host.take(active.host(), data, &mut delta)?
                    {
                        // This is no work of the rule, so it is no reason to repeat the rules.
                        evaluation.clear_traversals();
                    }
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
                            unseen_by_host |= facts.insert(&shape.node, &rule.node, fact);
                        }
                    }
                    for quad in additions.quads {
                        rule_changed |= insert_new(data, quad, &mut delta)?;
                    }
                    if unseen_by_host && let Some(active) = &evaluation.extensions {
                        active.host().facts_about_literals();
                    }
                    if rule_changed || unseen_by_host {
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

    /// What one rule gives for its focus nodes, none of which sees what another one gives.
    fn rule_additions(
        &self,
        shape: &Shape,
        rule: &Rule,
        data: &(impl GraphRead + ?Sized),
        options: &Options,
        evaluation: &mut Evaluation,
    ) -> Result<Additions> {
        let view = UnionGraph::new(data);
        let focus = self.selected_focus_nodes(shape, &view, options, evaluation)?;
        // Without selected focus nodes the rule is wrong even if it
        // has no node to apply to, as in pySHACL.
        if rule.unknown_condition && (options.focus_nodes.is_empty() || !focus.is_empty()) {
            return Err(Error::RuleLoad {
                message: "A SHACL Rule Condition must be an existing well-formed SHACL Shape.",
                link: "https://www.w3.org/TR/shacl-af/#condition",
            });
        }
        let functions = evaluation.functions.clone();
        let mut additions = Additions::default();
        for node in focus {
            let mut condition_results = Results::report();
            for &condition in &rule.conditions {
                self.evaluate_batch(
                    condition,
                    std::slice::from_ref(&node),
                    &view,
                    &mut condition_results,
                    evaluation,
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
                        evaluation,
                        None,
                        None,
                    )?;
                    Ok(results.is_empty())
                };
                let subjects = expressions[0].evaluate(&node, &view, &functions, &mut filter)?;
                let predicates = expressions[1].evaluate(&node, &view, &functions, &mut filter)?;
                let objects = expressions[2].evaluate(&node, &view, &functions, &mut filter)?;
                for s in subjects {
                    for p in &predicates {
                        for o in &objects {
                            let predicate =
                                crate::constraints::named(p.clone(), "TripleRule predicate")?;
                            if matches!(s, Term::Triple(_)) {
                                subject(&s)?;
                            }
                            additions.insert(s.clone(), predicate, o.clone());
                        }
                    }
                }
            }
            if rule.extension {
                for triple in self.extension_rule(shape, rule, &node, &view, evaluation)? {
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
        Ok(additions)
    }
}
