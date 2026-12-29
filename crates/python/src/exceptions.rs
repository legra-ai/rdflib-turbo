//! The exceptions of the SHACL engine.
//!
//! Each names `rdflib_turbo._native` as its module and is registered there as
//! well as in `shacl`. A class that Python cannot import cannot be pickled, and
//! then an error in a worker process does not reach its caller.
use pyo3::create_exception;
use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyshacl_turbo_engine::DeclarationKind;

create_exception!(rdflib_turbo._native, ValidationFailure, PyValueError);
create_exception!(rdflib_turbo._native, ShapeLoadFailure, PyValueError);
create_exception!(rdflib_turbo._native, ConstraintLoadFailure, PyValueError);
create_exception!(
    rdflib_turbo._native,
    ReportableRuntimeFailure,
    PyRuntimeError
);
create_exception!(
    rdflib_turbo._native,
    RuleLoadFailure,
    ReportableRuntimeFailure
);
// A declaration in the shapes graph that cannot be used. These are the classes
// that callers already catch, one for each kind of declaration.
create_exception!(rdflib_turbo._native, MalformedDeclaration, PyValueError);
create_exception!(rdflib_turbo._native, MalformedShape, MalformedDeclaration);
create_exception!(
    rdflib_turbo._native,
    MalformedConstraint,
    MalformedDeclaration
);
create_exception!(rdflib_turbo._native, MalformedRule, MalformedDeclaration);
create_exception!(rdflib_turbo._native, UnknownRuleType, PyNotImplementedError);

/// The Python exception for a declaration of this kind.
pub fn malformed(kind: DeclarationKind, message: String) -> PyErr {
    match kind {
        DeclarationKind::Shape => MalformedShape::new_err(message),
        DeclarationKind::Constraint => MalformedConstraint::new_err(message),
        DeclarationKind::Rule => MalformedRule::new_err(message),
        DeclarationKind::RuleType => UnknownRuleType::new_err(message),
        _ => MalformedDeclaration::new_err(message),
    }
}

/// Adds the exceptions to a module.
pub fn register_exceptions(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add("ValidationFailure", py.get_type::<ValidationFailure>())?;
    module.add("ShapeLoadFailure", py.get_type::<ShapeLoadFailure>())?;
    module.add(
        "ConstraintLoadFailure",
        py.get_type::<ConstraintLoadFailure>(),
    )?;
    module.add(
        "ReportableRuntimeFailure",
        py.get_type::<ReportableRuntimeFailure>(),
    )?;
    module.add("RuleLoadFailure", py.get_type::<RuleLoadFailure>())?;
    module.add(
        "MalformedDeclaration",
        py.get_type::<MalformedDeclaration>(),
    )?;
    module.add("MalformedShape", py.get_type::<MalformedShape>())?;
    module.add("MalformedConstraint", py.get_type::<MalformedConstraint>())?;
    module.add("MalformedRule", py.get_type::<MalformedRule>())?;
    module.add("UnknownRuleType", py.get_type::<UnknownRuleType>())
}
