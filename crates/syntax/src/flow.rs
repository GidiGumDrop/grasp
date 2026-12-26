//! Data flow as every extractor writes it down.

use grasp_ir::{Flow, Ir, Name};
use std::collections::HashSet;

/// Where a value comes from, and whether it is that value (`copy`) or made from it (`derived`).
pub type Sources = Vec<(String, &'static str)>;

/// The sources of a value made from one that has the sources `from`.
pub fn derived(from: Sources) -> Sources {
    from.into_iter()
        .map(|(from, _)| (from, "derived"))
        .collect()
}

/// Each source once.
pub fn distinct(mut from: Sources) -> Sources {
    let mut seen = HashSet::new();
    from.retain(|source| seen.insert(source.clone()));
    from
}

/// Lets each of the sources flow to `to`.
pub fn push_flows<N: Name>(ir: &mut Ir<N>, to: &str, sources: Sources) {
    let flows = sources.into_iter().map(|(from, kind)| Flow {
        from,
        to: to.to_string(),
        kind,
    });
    ir.flows.extend(flows);
}
