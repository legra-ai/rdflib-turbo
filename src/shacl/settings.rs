//! Strict validation settings and caller-thread inference configuration capture.
use super::SharedShapes;
use crate::inference::{InferenceOptions, InferenceRequest, SignalPublisher};
use oxigraph::model::Term;
use pyo3::exceptions::{PyNotImplementedError, PyValueError};
use pyo3::prelude::*;
use pyshacl_turbo_engine::Options;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use shacl_bindings::{FoundFunctions, Selected, selected_terms};
use std::fmt;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    None,
    Rdfs,
    Owlrl,
    Both,
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Rdfs => "rdfs",
            Self::Owlrl => "owlrl",
            Self::Both => "both",
        }
    }
}

pub(crate) struct InferenceStage {
    pub mode: Mode,
    pub request: InferenceRequest,
}

pub(super) struct Captured {
    pub options: Options,
    pub inference: Option<InferenceStage>,
    pub publisher: Publisher,
}

pub(super) struct Publisher {
    inference: Option<SignalPublisher>,
    comparison: shacl_bindings::ComparisonInvocation,
    functions: FoundFunctions,
}

impl Captured {
    pub(super) fn complete<T>(
        publisher: Publisher,
        py: Python<'_>,
        result: crate::Result<T>,
    ) -> PyResult<T> {
        if let Some(inference) = publisher.inference {
            inference.publish(py)?;
        }
        publisher.comparison.publisher.publish(py)?;
        publisher.functions.raised()?;
        result.map_err(crate::error)
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    inference: Option<Mode>,
    data_namespaces: Vec<(String, String)>,
    iterate_rules: bool,
    max_rule_iterations: usize,
    max_validation_depth: usize,
    allow_infos: bool,
    allow_warnings: bool,
    abort_on_first: bool,
    focus_nodes: Vec<String>,
    use_shapes: Vec<String>,
    /// More focus nodes, as exact terms. A caller asks for literals and blank nodes by this
    /// name: `focus_nodes` refuses them, as pySHACL's option of that name has only IRIs.
    focus_terms: Vec<Selected>,
    /// More selected shapes, as exact terms.
    shape_terms: Vec<Selected>,
}

impl Default for Settings {
    fn default() -> Self {
        let defaults = Options::default();
        Self {
            inference: None,
            data_namespaces: Vec::new(),
            iterate_rules: defaults.iterate_rules,
            max_rule_iterations: defaults.max_rule_iterations,
            max_validation_depth: defaults.max_validation_depth,
            allow_infos: defaults.allow_infos,
            allow_warnings: defaults.allow_warnings,
            abort_on_first: defaults.abort_on_first,
            focus_nodes: Vec::new(),
            use_shapes: Vec::new(),
            focus_terms: Vec::new(),
            shape_terms: Vec::new(),
        }
    }
}

impl Settings {
    fn options(self) -> PyResult<Options> {
        fn nodes(iris: Vec<String>, terms: Vec<Selected>) -> PyResult<Vec<Term>> {
            let mut values: Vec<_> = iris.into_iter().map(Selected::Iri).collect();
            values.extend(terms);
            selected_terms(values).map_err(|e| PyValueError::new_err(e.to_string()))
        }
        Ok(Options {
            iterate_rules: self.iterate_rules,
            max_rule_iterations: self.max_rule_iterations,
            max_validation_depth: self.max_validation_depth,
            allow_infos: self.allow_infos,
            allow_warnings: self.allow_warnings,
            abort_on_first: self.abort_on_first,
            focus_nodes: nodes(self.focus_nodes, self.focus_terms)?,
            use_shapes: nodes(self.use_shapes, self.shape_terms)?,
            namespaces: self.data_namespaces,
            comparison: pyshacl_turbo_engine::CoreComparisonPolicy::NativeSparql,
            // Borrowed dataset validation is fully native; Python extensions
            // validate through the standalone bindings' host.
            extensions: None,
            // Set by the callers that have the shapes.
            registered: None,
        })
    }
}

struct SettingsMap;
impl<'de> Visitor<'de> for SettingsMap {
    type Value = Settings;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a validation settings object")
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> std::result::Result<Settings, A::Error> {
        Settings::deserialize(MapAccessDeserializer::new(map))
    }
}

impl Settings {
    fn decode(source: &str) -> PyResult<Self> {
        let mut parser = serde_json::Deserializer::from_str(source);
        let settings = parser
            .deserialize_map(SettingsMap)
            .map_err(|error| PyValueError::new_err(error.to_string()))?;
        parser
            .end()
            .map_err(|error| PyValueError::new_err(error.to_string()))?;
        Ok(settings)
    }
}

impl Settings {
    pub(super) fn parse(source: &str) -> PyResult<Options> {
        let settings = Self::decode(source)?;
        if settings
            .inference
            .is_some_and(|mode| !matches!(mode, Mode::None))
        {
            return Err(PyNotImplementedError::new_err(
                "Native rule expansion and this source adapter do not implement validation pre-inference",
            ));
        }
        settings.options()
    }

    pub(super) fn capture_rules(
        py: Python<'_>,
        source: &str,
        shapes: &SharedShapes,
    ) -> PyResult<(Options, Publisher)> {
        let mut options = Self::parse(source)?;
        let comparison = shapes.comparison_host.capture(py)?;
        options.comparison = comparison.authority();
        let functions = FoundFunctions::find(py, &shapes.inner)?;
        options.registered = functions.registered();
        Ok((
            options,
            Publisher {
                inference: None,
                comparison,
                functions,
            },
        ))
    }

    pub(super) fn capture(
        py: Python<'_>,
        source: &str,
        shapes: &SharedShapes,
    ) -> PyResult<Captured> {
        let settings = Self::decode(source)?;
        let mode = settings
            .inference
            .filter(|mode| !matches!(mode, Mode::None));
        let mut options = settings.options()?;
        let comparison = shapes.comparison_host.capture(py)?;
        options.comparison = comparison.authority();
        let functions = FoundFunctions::find(py, &shapes.inner)?;
        options.registered = functions.registered();
        let (inference, publisher) = match mode {
            Some(mode) => {
                let (request, publisher) =
                    InferenceRequest::capture(py, None, InferenceOptions::pyshacl_pre_inference())?;
                (Some(InferenceStage { mode, request }), Some(publisher))
            }
            None => (None, None),
        };
        Ok(Captured {
            options,
            inference,
            publisher: Publisher {
                inference: publisher,
                comparison,
                functions,
            },
        })
    }
}
