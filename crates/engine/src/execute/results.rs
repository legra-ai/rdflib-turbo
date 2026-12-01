//! Report output or a constant-space conformance probe over the same evaluator.

use super::*;

pub(super) enum Results<'a> {
    Report(Vec<Violation>),
    Probe {
        shapes: &'a [Shape],
        allowed: (bool, bool),
        failed: bool,
    },
}

impl<'a> Results<'a> {
    pub(super) fn report() -> Self {
        Self::Report(Vec::new())
    }

    pub(super) fn probe(shapes: &'a [Shape], allowed: (bool, bool)) -> Self {
        Self::Probe {
            shapes,
            allowed,
            failed: false,
        }
    }

    pub(super) fn nested(&self) -> Self {
        match self {
            Self::Report(_) => Self::report(),
            Self::Probe {
                shapes, allowed, ..
            } => Self::probe(shapes, *allowed),
        }
    }

    pub(super) fn push(&mut self, result: Violation) {
        match self {
            Self::Report(rows) => rows.push(result),
            Self::Probe {
                shapes,
                allowed: (infos, warnings),
                failed,
            } => {
                let severity = shapes[result.shape].severity.as_str().strip_prefix(SH);
                *failed |= !((severity == Some("Warning") && *warnings)
                    || (severity == Some("Info") && (*infos || *warnings)));
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Report(rows) => rows.is_empty(),
            Self::Probe { failed, .. } => !failed,
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Report(rows) => rows.len(),
            Self::Probe { failed, .. } => usize::from(*failed),
        }
    }

    pub(super) fn retained_rows(&self) -> &[Violation] {
        match self {
            Self::Report(rows) => rows,
            Self::Probe { .. } => &[],
        }
    }

    pub(super) fn into_rows(self) -> Vec<Violation> {
        match self {
            Self::Report(rows) => rows,
            // Probes retain only conformance; discarded nested details are empty.
            Self::Probe { .. } => Vec::new(),
        }
    }
}
