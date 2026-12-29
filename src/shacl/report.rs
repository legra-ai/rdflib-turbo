//! Serialize the report before its transaction can commit.
use crate::Result;
use pyo3::Python;
use pyshacl_turbo_engine::{LeftOutFacts, ValidationReport};

pub(crate) struct Report {
    conforms: bool,
    graph: super::report_terms::Batch,
    text: String,
    warnings: Vec<String>,
    diagnostics: bool,
    left_out: Vec<LeftOutFacts>,
}

impl Report {
    pub(crate) fn try_new(report: ValidationReport) -> Result<Self> {
        let graph = super::report_terms::ReportTerms::encode(&report.graph)?;
        Ok(Self {
            conforms: report.conforms,
            graph,
            text: report.text,
            warnings: report.recursion_warnings,
            diagnostics: false,
            left_out: Vec::new(),
        })
    }

    pub(crate) fn with_diagnostics(mut self, diagnostics: bool) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    /// The caller also gets the facts of rules, without those about literals.
    pub(crate) fn beside_graph(mut report: ValidationReport) -> Result<Self> {
        let left_out = std::mem::take(&mut report.left_out);
        Ok(Self {
            left_out,
            ..Self::try_new(report)?
        })
    }

    pub(crate) fn without_graph(mut self) -> Self {
        self.left_out.clear();
        self
    }

    pub(crate) fn has_diagnostics(&self) -> bool {
        self.diagnostics
    }

    pub(crate) fn into_output(self) -> super::Output {
        if !self.left_out.is_empty() {
            Python::attach(|py| shacl_bindings::log_left_out_facts(py, &self.left_out));
        }
        (self.conforms, self.graph, self.text, self.warnings)
    }
}
