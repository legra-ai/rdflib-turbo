use pyo3::prelude::*;
use pyshacl_turbo_engine::CompiledShapes;

/// Warn, in the log `rdflib_turbo.shacl`, of each target query that can never
/// find a node. SHACL has no place for it in the report.
///
/// Call this wherever new shapes are compiled, but not for a selection from a
/// program whose own compilation has warned already.
pub fn log_shape_warnings(py: Python<'_>, program: &CompiledShapes) {
    if program.shapes_with_empty_targets().is_empty() {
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
        Ok(())
    };
    // The shapes are fine: a failing log handler must not undo that.
    drop(warn());
}
