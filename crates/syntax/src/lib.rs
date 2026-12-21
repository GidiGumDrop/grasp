//! What every tree-sitter extractor shares: deep recursion, the line of a syntax error, and
//! parsing many files on all cores.

use grasp_ir::{Binding, Ir, Scope, ScopeKind};
use std::collections::{BTreeMap, HashMap};
use tree_sitter::Node;

/// Quote a string for use inside pre-rendered ASP node terms (`local("f","x")`).
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("<U+{:04X}>", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// First 8 bytes of a digest rendered as 16 lowercase hex chars (one allocation).
pub fn hex8(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 16];
    for (i, &b) in digest.iter().take(8).enumerate() {
        buf[i * 2] = HEX[(b >> 4) as usize];
        buf[i * 2 + 1] = HEX[(b & 0x0f) as usize];
    }
    String::from_utf8(buf.to_vec()).expect("hex is ASCII")
}

/// Append `Flow` edges from every extracted source expression into `dst`.
pub fn push_flows(ir: &mut Ir, dst: &str, sources: Vec<(String, &'static str)>) {
    for (from, kind) in sources {
        ir.flows.push(grasp_ir::Flow {
            from,
            to: dst.to_string(),
            kind,
        });
    }
}

/// First named child of `n` that is not a comment.
pub fn first_non_comment(n: Node) -> Option<Node> {
    nth_non_comment(n, 0)
}

/// `idx`-th named child of `n` skipping comment nodes.
pub fn nth_non_comment(n: Node, idx: usize) -> Option<Node> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|k| k.kind() != "comment")
        .nth(idx)
}

/// Ensure a scope entry exists in `ir.scopes`.
pub fn new_scope(ir: &mut Ir, sym: &str, kind: ScopeKind, parent: Option<&str>) {
    ir.scopes.entry(sym.into()).or_insert_with(|| Scope {
        kind,
        parent: parent.map(String::from),
        names: BTreeMap::new(),
    });
}

/// Record a name binding in `scope` when that scope exists.
pub fn bind(ir: &mut Ir, scope: &str, name: &str, b: Binding) {
    if let Some(s) = ir.scopes.get_mut(scope) {
        s.names.entry(name.into()).or_default().push(b);
    }
}

/// Assign a stable 1-based site number for a call node byte span.
pub fn site(sites: &mut HashMap<(usize, usize), u32>, n: Node) -> u32 {
    let k = (n.start_byte(), n.end_byte());
    let next = sites.len() as u32 + 1;
    *sites.entry(k).or_insert(next)
}

/// Visit every named child of `n`.
pub fn for_each_child(n: Node, mut f: impl FnMut(Node)) {
    let mut c = n.walk();
    for k in n.named_children(&mut c) {
        f(k);
    }
}

/// If `n`'s first named child is a call of kind `call_kind`, record it as discarded.
pub fn record_discarded(
    ir: &mut Ir,
    sites: &mut HashMap<(usize, usize), u32>,
    n: Node,
    call_kind: &str,
) {
    if let Some(inner) = first_non_comment(n)
        && inner.kind() == call_kind
    {
        let s = site(sites, inner);
        ir.discarded
            .push(((inner.start_position().row + 1) as u32, s));
    }
}

/// Runs `f` with stack to spare, however deeply the tree nests.
pub fn deep<R>(f: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(128 * 1024, 4 * 1024 * 1024, f)
}

/// The line (from 1) of the first error or missing node under `n`.
pub fn first_error(n: Node) -> usize {
    let mut c = n.walk();
    for k in n.children(&mut c) {
        if k.is_error() || k.is_missing() {
            return k.start_position().row + 1;
        }
        if k.has_error() {
            return first_error(k);
        }
    }
    n.start_position().row + 1
}

/// `f` of every item, in their order, spread over the cores.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < 8 {
        return items.iter().map(f).collect();
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return mine;
                        };
                        mine.push((i, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("a worker thread panicked"))
            .collect()
    });
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, r) in done.into_iter().flatten() {
        out[i] = Some(r);
    }
    out.into_iter()
        .map(|r| r.expect("every item done"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn par_map_keeps_the_order() {
        let xs: Vec<u64> = (0..1000).collect();
        assert_eq!(
            super::par_map(&xs, |x| x * 2),
            xs.iter().map(|x| x * 2).collect::<Vec<_>>()
        );
        assert_eq!(super::par_map(&xs[..3], |x| x + 1), vec![1, 2, 3]);
    }
}
