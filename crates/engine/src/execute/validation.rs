use super::report_namespaces::ReportNamespaces;
use super::*;
use crate::graph_write::GraphWrite;
use crate::literal_facts::LiteralFacts;

impl CompiledShapes {
    /// Expand rules, then discover validation targets on the resulting graph.
    pub fn validate(&self, data: &mut Dataset, options: Options) -> Result<ValidationReport> {
        self.expand_and_validate(data, options)
    }

    /// The report also uses what the rules say about literals, which `data` never gets.
    pub(super) fn expand_and_validate(
        &self,
        data: &mut (impl GraphWrite + ?Sized),
        options: Options,
    ) -> Result<ValidationReport> {
        let mut facts = LiteralFacts::default();
        let warnings = self.expand_rules_inner(data, &mut facts, options.clone(), None)?;
        let mut report = match facts.with(&*data) {
            None => self.validate_expanded(&*data, options, warnings)?,
            Some(both) => self.validate_expanded(&both, options, warnings)?,
        };
        report.left_out = facts.into_left_out();
        Ok(report)
    }

    /// Validate a borrowed indexed source without copying it or permitting rule mutation.
    /// Named graphs participate through a streaming union; callbacks borrow the same source.
    pub fn validate_readonly(
        &self,
        data: &(impl GraphRead + ?Sized),
        options: Options,
    ) -> Result<ValidationReport> {
        if options.max_rule_iterations == 0 {
            return Err(Error::Invalid(
                "max_rule_iterations must be positive".into(),
            ));
        }
        if self.has_active_rules(&options) {
            return Err(Error::Invalid(
                "Readonly validation cannot execute active rules".into(),
            ));
        }
        self.validate_expanded(data, options, Vec::new())
    }

    pub(super) fn validate_expanded(
        &self,
        data: &(impl GraphRead + ?Sized),
        options: Options,
        warnings: Vec<String>,
    ) -> Result<ValidationReport> {
        let union = UnionGraph::new(data);
        self.validate_view(&union, data, options, warnings)
    }

    /// Validate one actual non-context source without union representative rereads.
    /// Only the compiler's selected-frame catalog is admitted; no rules can run.
    pub fn validate_selected_graph(
        &self,
        data: &(impl GraphRead + ?Sized),
        options: Options,
    ) -> Result<ValidationReport> {
        if !self.uses_selected_frames_only() || options.max_rule_iterations == 0 {
            return Err(Error::Invalid(
                "Program requires indexed DATA validation".into(),
            ));
        }
        let view = crate::ScopedGraph::new(data, GraphName::DefaultGraph);
        self.validate_view(&view, data, options, Vec::new())
    }

    /// Every shape in `sh:order`, or the selected shapes in the caller's order.
    fn entry_shapes(&self, use_shapes: &[Term]) -> Vec<usize> {
        if use_shapes.is_empty() {
            return self.execution_order.clone();
        }
        use_shapes
            .iter()
            .filter_map(|node| self.shapes.iter().position(|shape| &shape.node == node))
            .collect()
    }

    fn validate_view(
        &self,
        data: &(impl GraphRead + ?Sized),
        display_data: &(impl GraphRead + ?Sized),
        options: Options,
        warnings: Vec<String>,
    ) -> Result<ValidationReport> {
        let mut evaluation = Evaluation::new(options.max_validation_depth);
        evaluation.strict_recursion = self.options.conditional_shapes;
        evaluation.allowed_severities = (options.allow_infos, options.allow_warnings);
        evaluation.warnings = warnings;
        evaluation.comparison = options.comparison.clone();
        evaluation.abort = options
            .abort_on_first
            .then_some((options.allow_infos, options.allow_warnings));
        evaluation.functions = self.functions.with_registered(options.registered.as_ref());
        self.activate_extensions(&options, &mut evaluation)?;
        let log = std::cell::RefCell::new(super::description_log::DescriptionLog::default());
        let mut violations = Results::logged(&log);
        for index in self.entry_shapes(&options.use_shapes) {
            let shape = &self.shapes[index];
            if shape.deactivated {
                continue;
            }
            let targets = crate::SelectedTargetsRef::new(&shape.targets);
            let source_focus = if options.use_shapes.is_empty() || options.focus_nodes.is_empty() {
                if targets.is_core()
                    && shape.extension_targets.is_empty()
                    && (targets.classes().next().is_some()
                        || targets.implicit_classes().next().is_some())
                {
                    data.selected_focus_source()
                        .map(|source| {
                            source.acquire_focus(
                                targets,
                                (!options.focus_nodes.is_empty())
                                    .then_some(options.focus_nodes.as_slice()),
                            )
                        })
                        .transpose()?
                } else {
                    None
                }
            } else {
                None
            };
            let lexical_focus;
            let focus_nodes = if let Some(batch) = &source_focus {
                batch.words()
            } else {
                lexical_focus =
                    self.selected_focus_nodes(shape, data, &options, &mut evaluation)?;
                &lexical_focus
            };
            self.evaluate_batch(
                index,
                focus_nodes,
                data,
                &mut violations,
                &mut evaluation,
                None,
                source_focus.as_ref(),
            )?;
            drop(source_focus);
            if self.should_abort(violations.retained_rows(), &evaluation) {
                break;
            }
        }
        let conforms = violations.retained_rows().iter().all(|v| {
            let severity = &self.shapes[v.shape].severity;
            (options.allow_warnings && severity == &iri(SH, "Warning"))
                || ((options.allow_infos || options.allow_warnings) && severity == &iri(SH, "Info"))
        });
        let recursion_warnings = std::mem::take(&mut evaluation.warnings);
        drop(evaluation);
        let mut report = Dataset::new();
        let root: Term = BlankNode::default().into();
        add(
            &mut report,
            &root,
            iri(RDF, "type"),
            iri(SH, "ValidationReport").into(),
        )?;
        add(
            &mut report,
            &root,
            iri(SH, "conforms"),
            Literal::from(conforms).into(),
        )?;
        let mut text = format!(
            "Validation Report\nConforms: {}\n",
            if conforms { "True" } else { "False" }
        );
        if !violations.is_empty() {
            text.push_str(&format!("Results ({}):\n", violations.len()));
        }
        let mut shape_namespaces = ReportNamespaces::new(self.namespaces.clone());
        let mut data_namespaces = ReportNamespaces::new(options.namespaces);
        for (p, ns) in [("sh", SH), ("rdf", RDF), ("rdfs", RDFS), ("xsd", XSD)] {
            shape_namespaces.bind_default(p, ns);
            data_namespaces.bind_default(p, ns);
        }
        let shape_namespaces = shape_namespaces.into_bindings();
        let data_namespaces = data_namespaces.into_bindings();
        let display = crate::display::Display {
            shape_namespaces,
            data_namespaces,
            data: display_data,
            shapes: &self.graph,
            shape_terms: Default::default(),
            finished_shapes: Default::default(),
            finished_data: Default::default(),
        };
        let violations = violations.into_rows();
        log.into_inner().replay(self, &display);
        let mut clones = ReportClones::default();
        let mut descriptions = Vec::new();
        let mut boolean_values = Vec::new();
        let mut results = report.bulk_insert();
        for violation in violations {
            let mut description = String::new();
            self.write_result(
                &mut results,
                &root,
                "result",
                violation,
                data,
                &mut description,
                &mut clones,
                &mut boolean_values,
                &display,
            )?;
            descriptions.push(description);
        }
        drop(results);
        descriptions.sort();
        for description in descriptions {
            text.push_str(&description);
        }
        Ok(ValidationReport {
            conforms,
            graph: report,
            text,
            recursion_warnings,
            boolean_values,
            left_out: Vec::new(),
        })
    }
}
