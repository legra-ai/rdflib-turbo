use crate::catalog::{self, Entry, Module};
use crate::{MAX_PROFILE_BYTES, REFERENCES, Request, Selection};

/// A rejected configuration, before any data input or mutation.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// UTF-8 input exceeds its fixed limit.
    #[error("Conformance configuration exceeds 1024 UTF-8 bytes")]
    TooLong,
    /// Empty or whitespace-only input.
    #[error("Conformance configuration is empty")]
    Empty,
    /// Missing or extra separators, or an empty field.
    #[error("Malformed conformance field: {0}")]
    Malformed(String),
    /// Compatibility and standards forms cannot be mixed.
    #[error("Cannot mix compatibility and standards conformance")]
    MixedModes,
    /// The closed module/reference vocabulary does not contain the name.
    #[error("Unknown conformance component: {0}")]
    UnknownComponent(String),
    /// A component was specified more than once.
    #[error("Duplicate conformance component: {0}")]
    Duplicate(String),
    /// No fixed document or reference edition is registered for this value.
    #[error("Unknown conformance level {level} for {component}")]
    UnknownLevel {
        /// Module or reference component name.
        component: String,
        /// Unsupported or malformed version/edition.
        level: String,
    },
    /// A required reference or standards module is absent.
    #[error("Conformance selection requires {0}")]
    Missing(&'static str),
    /// Selected term domains cannot encode the requested module's results.
    #[error("Incompatible conformance levels: {0}")]
    Incompatible(&'static str),
}

impl Request {
    /// Parse a bounded request. Successful parsing does not activate its target.
    pub fn parse(original: &str) -> Result<Self, ParseError> {
        if original.len() > MAX_PROFILE_BYTES {
            return Err(ParseError::TooLong);
        }
        let source = original.trim_ascii();
        if source.is_empty() {
            return Err(ParseError::Empty);
        }
        let selection = if source == "current" {
            Selection::Current
        } else if let Some((_, values)) = source
            .split_once('=')
            .filter(|(key, _)| key.trim_ascii() == "compat")
        {
            if values.contains(';') {
                return Err(ParseError::MixedModes);
            }
            compatibility(values)?;
            Selection::Compatibility
        } else {
            Selection::Standards(standards(source)?)
        };
        Ok(Self {
            original: original.to_owned(),
            selection,
        })
    }
}

fn pair(source: &str, separator: char) -> Result<(&str, &str), ParseError> {
    let (key, value) = source
        .split_once(separator)
        .ok_or_else(|| ParseError::Malformed(source.to_owned()))?;
    let (key, value) = (key.trim_ascii(), value.trim_ascii());
    if key.is_empty() || value.is_empty() || value.contains(separator) {
        return Err(ParseError::Malformed(source.to_owned()));
    }
    Ok((key, value))
}

fn compatibility(source: &str) -> Result<(), ParseError> {
    let mut seen = [false; 3];
    for component in source.split(',') {
        let (name, level) = pair(component, '@')?;
        let index = REFERENCES
            .iter()
            .position(|(package, _)| *package == name)
            .ok_or_else(|| ParseError::UnknownComponent(name.to_owned()))?;
        if seen[index] {
            return Err(ParseError::Duplicate(name.to_owned()));
        }
        if level != REFERENCES[index].1 {
            return Err(ParseError::UnknownLevel {
                component: name.to_owned(),
                level: level.to_owned(),
            });
        }
        seen[index] = true;
    }
    for (index, (name, _)) in REFERENCES.iter().enumerate() {
        if !seen[index] {
            return Err(ParseError::Missing(name));
        }
    }
    Ok(())
}

fn standards(source: &str) -> Result<[Option<&'static Entry>; 9], ParseError> {
    let mut entries = [None; 9];
    for field in source.split(';') {
        let (key, level) = pair(field, '=')?;
        if key == "compat" {
            return Err(ParseError::MixedModes);
        }
        let module =
            Module::parse(key).ok_or_else(|| ParseError::UnknownComponent(key.to_owned()))?;
        if entries[module.index()].is_some() {
            return Err(ParseError::Duplicate(key.to_owned()));
        }
        entries[module.index()] =
            Some(
                catalog::lookup(module, level).ok_or_else(|| ParseError::UnknownLevel {
                    component: key.to_owned(),
                    level: level.to_owned(),
                })?,
            );
    }
    validate(&entries)?;
    Ok(entries)
}

fn validate(entries: &[Option<&Entry>; 9]) -> Result<(), ParseError> {
    let rdf = entries[Module::Rdf.index()].ok_or(ParseError::Missing("rdf"))?;
    for entry in entries.iter().flatten() {
        if entry.rdf12 && !rdf.rdf12 {
            return Err(ParseError::Incompatible("selected module requires RDF 1.2"));
        }
        if matches!(
            entry.module,
            Module::Sparql | Module::Af | Module::Inference
        ) {
            for dependency in [Module::Core, Module::Query] {
                let selected =
                    entries[dependency.index()].ok_or(ParseError::Missing(dependency.key()))?;
                if entry.rdf12 && !selected.rdf12 {
                    return Err(ParseError::Incompatible(
                        "SHACL 1.2 extension requires SHACL Core and SPARQL Query 1.2",
                    ));
                }
            }
        }
    }
    Ok(())
}
