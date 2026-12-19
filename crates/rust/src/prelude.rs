//! Names every Rust module sees without importing them: std's prelude, its macros, and the
//! built-in attributes.

/// Std's prelude (Rust 2021), as (name, path).
pub const PRELUDE: &[(&str, &str)] = &[
    ("AsMut", "std.convert.AsMut"),
    ("AsRef", "std.convert.AsRef"),
    ("Box", "std.boxed.Box"),
    ("Clone", "std.clone.Clone"),
    ("Copy", "std.marker.Copy"),
    ("Default", "std.default.Default"),
    ("DoubleEndedIterator", "std.iter.DoubleEndedIterator"),
    ("Drop", "std.ops.Drop"),
    ("Eq", "std.cmp.Eq"),
    ("Err", "std.result.Result.Err"),
    ("ExactSizeIterator", "std.iter.ExactSizeIterator"),
    ("Extend", "std.iter.Extend"),
    ("Fn", "std.ops.Fn"),
    ("FnMut", "std.ops.FnMut"),
    ("FnOnce", "std.ops.FnOnce"),
    ("From", "std.convert.From"),
    ("FromIterator", "std.iter.FromIterator"),
    ("Into", "std.convert.Into"),
    ("IntoIterator", "std.iter.IntoIterator"),
    ("Iterator", "std.iter.Iterator"),
    ("None", "std.option.Option.None"),
    ("Ok", "std.result.Result.Ok"),
    ("Option", "std.option.Option"),
    ("Ord", "std.cmp.Ord"),
    ("PartialEq", "std.cmp.PartialEq"),
    ("PartialOrd", "std.cmp.PartialOrd"),
    ("Result", "std.result.Result"),
    ("Send", "std.marker.Send"),
    ("Sized", "std.marker.Sized"),
    ("Some", "std.option.Option.Some"),
    ("String", "std.string.String"),
    ("Sync", "std.marker.Sync"),
    ("ToOwned", "std.borrow.ToOwned"),
    ("ToString", "std.string.ToString"),
    ("TryFrom", "std.convert.TryFrom"),
    ("TryInto", "std.convert.TryInto"),
    ("Unpin", "std.marker.Unpin"),
    ("Vec", "std.vec.Vec"),
    ("drop", "std.mem.drop"),
];

/// Macros std exports at its root, and so every crate can call.
pub const MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "column",
    "compile_error",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "include",
    "include_bytes",
    "include_str",
    "line",
    "matches",
    "module_path",
    "option_env",
    "panic",
    "print",
    "println",
    "stringify",
    "thread_local",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// Attributes the compiler defines.
pub const ATTRIBUTES: &[&str] = &[
    "allow",
    "automatically_derived",
    "bench",
    "cfg",
    "cfg_attr",
    "cold",
    "deny",
    "deprecated",
    "derive",
    "doc",
    "expect",
    "export_name",
    "forbid",
    "global_allocator",
    "ignore",
    "inline",
    "link",
    "macro_export",
    "macro_use",
    "must_use",
    "no_mangle",
    "non_exhaustive",
    "path",
    "repr",
    "should_panic",
    "test",
    "track_caller",
    "used",
    "warn",
];

pub fn prelude(name: &str) -> Option<&'static str> {
    PRELUDE
        .binary_search_by(|(n, _)| n.cmp(&name))
        .ok()
        .map(|i| PRELUDE[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_for_search() {
        assert!(PRELUDE.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(MACROS.windows(2).all(|w| w[0] < w[1]));
        assert!(ATTRIBUTES.windows(2).all(|w| w[0] < w[1]));
    }
}
