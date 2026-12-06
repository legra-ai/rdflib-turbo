//! One native resolver and identity check for provider-owned SHACL artifacts.

use pyo3::exceptions::{PyNotImplementedError, PyValueError};
use pyo3::prelude::*;
use turbo_conformance::Request;

/// Resolve through the shared registry before reading input or compiling shapes.
pub fn resolve(source: &str) -> PyResult<Request> {
    let request = Request::parse(source).map_err(|e| PyValueError::new_err(e.to_string()))?;
    request
        .require_available()
        .map_err(|e| PyNotImplementedError::new_err(e.to_string()))?;
    Ok(request)
}

/// Require the same semantic policy without replacing either immutable owner.
pub fn require_match(expected: &Request, actual: &Request) -> PyResult<()> {
    if expected != actual {
        return Err(PyValueError::new_err(
            "Conformance selection conflicts with the immutable owner policy",
        ));
    }
    Ok(())
}

/// Preflight an explicit operation selection against its retained artifact.
pub fn require(expected: &Request, source: &str) -> PyResult<()> {
    require_match(expected, &resolve(source)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_identity_ignores_request_spelling_but_rejects_other_domains() {
        Python::initialize();
        Python::attach(|_| {
            require_match(&resolve(" current ").unwrap(), &resolve("current").unwrap()).unwrap();
            // Compare typed declared targets without activating them publicly.
            let other = Request::parse("rdf=1.1").unwrap();
            assert!(require_match(&Request::default(), &other).is_err());
            assert!(resolve("rdf=1.1").is_err());
            assert!(resolve("latest").is_err());
        });
    }
}
