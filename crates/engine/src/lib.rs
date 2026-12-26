//! Stratified .lp rules over facts, kept up to date as facts change.

mod aggregate;
pub mod batch;
pub mod demand;
pub mod eval;
mod ir;
mod lex;
pub mod live;
mod locality;
mod need;
mod part;
mod pat;
mod plan;
pub mod read;
pub mod rel;
mod rows;
mod run;
mod scan;
pub mod split;
pub mod store;
mod strata;
pub mod syntax;

pub use eval::Engine;
