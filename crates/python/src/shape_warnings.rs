use pyo3::prelude::*;
use pyshacl_turbo_engine::oxigraph::model::*;
use pyshacl_turbo_engine::{CompiledShapes, LeftOutFacts};

/// Warn of a constraint whose only suitable validator is in JavaScript, when that does not run.
pub fn log_ignored_constraint(py: Python<'_>, shape: &Term, component: &NamedNode) {
    let warn = || -> PyResult<()> {
        py.import("logging")?
            .call_method1("getLogger", ("rdflib_turbo.shacl",))?
            .call_method1(
                "warning",
                (
                    "Shape %s: the constraint of component %s is ignored, because for this kind of \
                     shape the component only has a validator in JavaScript, which runs only with \
                     js=True (SHACL 1.0, section 6.2.3)",
                    shape.to_string(),
                    component.to_string(),
                ),
            )?;
        Ok(())
    };
    // The shapes are fine: a failing log handler must not undo that.
    drop(warn());
}

/// Warn, in the log `rdflib_turbo.shacl`, of each target query that can never
/// find a node, of each constraint that validation ignores, and of each
/// property shape that is missing. SHACL has no place for them in the report.
///
/// Call this wherever new shapes are compiled, but not for a selection from a
/// program whose own compilation has warned already.
pub fn log_shape_warnings(py: Python<'_>, program: &CompiledShapes) {
    if program.shapes_with_empty_targets().is_empty()
        && program.ignored_constraints().is_empty()
        && program.missing_property_shapes().is_empty()
    {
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
                     has no suitable validator for this kind of shape (SHACL 1.0, section 6.2.3)",
                    ignored.shape.to_string(),
                    ignored.component.to_string(),
                ),
            )?;
        }
        for missing in program.missing_property_shapes() {
            logger.call_method1(
                "warning",
                (
                    "Shape %s: the shapes graph says nothing about %s, a value of its sh:property. \
                     Validation fails for a node that needs this shape. The name may be \
                     misspelled, or a vocabulary is missing",
                    missing.shape.to_string(),
                    missing.property.to_string(),
                ),
            )?;
        }
        Ok(())
    };
    // The shapes are fine: a failing log handler must not undo that.
    drop(warn());
}

/// Warn, once for each rule, of facts about literals that the graph given back does not have.
pub fn log_left_out_facts(py: Python<'_>, left_out: &[LeftOutFacts]) {
    for facts in left_out {
        warn(py, facts.to_string());
    }
}

/// Warn that a function outside the engine cannot see what rules say about literals.
pub fn log_unseen_facts(py: Python<'_>, count: usize) {
    warn(
        py,
        format!(
            "A function or rule in JavaScript or Python gets the data without {count} statements \
             about literals that rules or inference gave, because a graph of RDFLib has no \
             literals as subjects. Its answer can be wrong if it needs them"
        ),
    );
}

fn warn(py: Python<'_>, message: String) {
    let warn = || -> PyResult<()> {
        py.import("logging")?
            .call_method1("getLogger", ("rdflib_turbo.shacl",))?
            .call_method1("warning", ("%s", message))?;
        Ok(())
    };
    // The answer is right: a failing log handler must not undo that.
    drop(warn());
}
