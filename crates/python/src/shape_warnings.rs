use pyo3::prelude::*;
use pyshacl_turbo_engine::CompiledShapes;

/// Warn, in the log `rdflib_turbo.shacl`, of each target query that can never
/// find a node, and of each constraint that validation ignores. SHACL has no
/// place for them in the report.
///
/// Call this wherever new shapes are compiled, but not for a selection from a
/// program whose own compilation has warned already.
pub fn log_shape_warnings(py: Python<'_>, program: &CompiledShapes) {
    if program.shapes_with_empty_targets().is_empty() && program.ignored_constraints().is_empty() {
        return;
    }
    let warn = || -> PyResult<()> {
        let logger = py
            .import("logging")?
            .call_method1("getLogger", ("rdflib_turbo.shacl",))?;
        for shape in program.shapes_with_empty_targets() {
            logger.call_method1(
                "warning",
                (
                    "Shape %s: the query of its target never gives ?this a value, so it finds no \
                     nodes, and the shape checks nothing through this target",
                    shape.to_string(),
                ),
            )?;
        }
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
