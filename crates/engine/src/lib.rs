//! Stratified .lp rules over facts, kept up to date as facts change.

mod aggregate;
pub mod eval;
mod ir;
mod pat;
mod plan;
pub mod read;
pub mod rel;
mod run;
pub mod store;
mod strata;
pub mod syntax;

pub use eval::Engine;
