//! grasp: rules about code that are both what an agent reads and the check it has to pass.
//! The pipeline: source (files) -> extract (IR) -> link (resolve names) -> facts -> engine
//! (verdicts) -> cli, or serve to keep it all in memory between checks.

mod args;
pub mod author;
pub mod baseline;
pub mod check;
pub mod cli;
mod commands;
pub mod connect;
mod cvss;
mod declared;
pub mod external;
pub mod external_packs;
pub mod facts;
pub mod glob;
pub mod guard;
pub mod help;
pub mod history;
pub mod hook;
pub mod init;
pub mod json;
pub mod json_parse;
pub mod language;
pub mod learn;
pub mod logic;
pub mod mcp;
pub mod once;
pub mod options;
pub mod osv;
pub mod outcome;
pub mod packs;
mod pipeline;
pub mod program;
pub mod project;
pub mod query;
pub mod reads;
pub mod report;
pub mod rules;
pub mod scip;
pub mod serve;
pub mod show;
pub mod source;
pub mod spec;
pub mod style;
pub mod survey;
pub mod text;
pub mod trace;
