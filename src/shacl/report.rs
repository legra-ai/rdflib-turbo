//! Serialize the report before its transaction can commit.
use crate::Result;
use pyshacl_turbo_engine::ValidationReport;

pub(crate) struct Report {
    conforms: bool,
    graph: super::report_terms::Batch,
    text: String,
    warnings: Vec<String>,
    diagnostics: bool,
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
        })
    }

    pub(crate) fn with_diagnostics(mut self, diagnostics: bool) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub(crate) fn has_diagnostics(&self) -> bool {
        self.diagnostics
    }

    pub(crate) fn into_output(self) -> super::Output {
        (self.conforms, self.graph, self.text, self.warnings)
    }
}
