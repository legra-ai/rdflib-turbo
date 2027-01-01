//! `SERVICE`: what to ask each endpoint, and its answers as input of the statement.
//!
//! The caller sends the requests. See ADR 0096.

mod answer;
mod api;
mod envelope;
mod pattern;
mod reader;
mod round;
mod site;
mod statement;
#[cfg(test)]
mod tests;

pub(super) use api::NativeServices;
pub(super) use reader::{Question, rows};
pub(super) use statement::{ServiceUpdate, asks, operation_asks};
