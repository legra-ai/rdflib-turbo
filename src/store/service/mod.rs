//! `SERVICE`: what to ask each endpoint, and its answers as input of the statement.
//!
//! The caller sends the requests. See ADR 0096.

mod answer;
mod api;
mod pattern;
mod reader;
mod round;
mod site;
mod statement;

pub(super) use api::NativeServices;
pub(super) use reader::{Question, rows};
pub(super) use statement::{ServiceUpdate, refuse_operations, refuse_query};
