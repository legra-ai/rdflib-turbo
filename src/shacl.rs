//! SHACL executes where its dataset or transaction is owned. No Rust pointer crosses a DSO.
mod settings;
pub(crate) use settings::InferenceStage;
#[cfg(test)]
pub(crate) use settings::Mode as InferenceMode;
use settings::Settings;

mod report;
pub(crate) use report::Report;

mod commit;
mod dataset_validation;
mod expansion;
mod failure;
mod inferred_dataset;
mod inoculation;
pub(crate) use inoculation::{Inoculation, InoculationScope};
#[cfg(test)]
mod provider_binding_tests;
mod registration;
mod report_terms;
mod shared_shapes;
mod standalone_inference;

pub(crate) use failure::error;
pub(crate) use registration::{register, register_standalone};
pub(crate) use report_terms::Output;
pub(crate) use shared_shapes::SharedShapes;

#[cfg(test)]
mod read_lock_tests;
