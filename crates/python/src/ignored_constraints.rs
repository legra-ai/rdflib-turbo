use pyo3::prelude::*;
use pyshacl_turbo_engine::CompiledShapes;

/// Warn, in the log `rdflib_turbo.shacl`, of each constraint that validation
/// ignores. SHACL has no place for it in the report.
///
/// Call this wherever new shapes are compiled, but not for a selection from a
/// program whose own compilation has warned already.
pub fn log_ignored_constraints(py: Python<'_>, program: &CompiledShapes) {
    if program.ignored_constraints().is_empty() {
        return;
    }
    let warn = || -> PyResult<()> {
        let logger = py
            .import("logging")?
            .call_method1("getLogger", ("rdflib_turbo.shacl",))?;
        for ignored in program.ignored_constraints() {
            logger.call_method1(
                "warning",
                (
                    "Shape %s: the constraint of component %s is ignored, because the component \
                     has no validator for this kind of shape (SHACL 1.0, section 6.2.3)",
                    ignored.shape.to_string(),
                    ignored.component.to_string(),
                ),
            )?;
        }
        Ok(())
    };
    // The shapes are fine: a failing log handler must not undo that.
    drop(warn());
}
