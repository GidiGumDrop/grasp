//! grasp: rules about code that are both what an agent reads and the check it has to pass.
//! The pipeline: source (files) -> extract (IR) -> link (resolve names) -> facts -> engine
//! (verdicts) -> cli, or serve to keep it all in memory between checks.

pub mod baseline;
pub mod check;
pub mod cli;
pub mod external;
pub mod facts;
mod facts_stream;
pub mod guard;
pub mod init;
pub mod json;
pub mod json_parse;
pub mod mcp;
pub mod osv;
pub mod outcome;
pub mod packs;
pub mod program;
pub mod report;
pub mod rules;
mod rules_patterns;
pub mod scip;
pub mod serve;
pub mod source;
pub mod spec;
