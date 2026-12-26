//! What a file is for, going by its path.

/// Whether a file is a component of Vue, Svelte or Astro, of which only the names in it are read.
pub fn is_component(path: &str) -> bool {
    [".vue", ".svelte", ".astro"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

/// What a file is for, by where it is and what it is called: `test`, `example`, `component` or
/// `code`.
pub fn file_kind(path: &str) -> &'static str {
    const TESTS: [&str; 14] = [
        "test",
        "tests",
        "__tests__",
        "testing",
        "testdata",
        "test_utils",
        "__fixtures__",
        "fixtures",
        "__mocks__",
        "e2e",
        "spec",
        "bench",
        "benches",
        "benchmarks",
    ];
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let named = stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem == "conftest"
        || name.ends_with(".bats")
        || stem.contains(".test")
        || stem.contains(".spec");
    let mut kind = if is_component(path) {
        "component"
    } else {
        "code"
    };
    for dir in parts {
        if TESTS.contains(&dir) {
            return "test";
        }
        if matches!(dir, "examples" | "example") {
            kind = "example";
        }
    }
    if named { "test" } else { kind }
}

#[cfg(test)]
mod tests {
    use super::file_kind;

    #[test]
    fn files_are_told_apart_by_place_and_name() {
        for (path, kind) in [
            ("src/a.py", "code"),
            ("src/latest.py", "code"),
            ("test_a.py", "test"),
            ("pkg/a_test.go", "test"),
            ("tests/helpers.py", "test"),
            ("src/a.test.ts", "test"),
            ("src/a.spec.tsx", "test"),
            ("examples/b/main.rs", "example"),
            ("examples/b/tests/main.rs", "test"),
            ("crates/x/benches/y.rs", "test"),
            ("src/contest/a.ts", "code"),
        ] {
            assert_eq!(file_kind(path), kind, "{path}");
        }
    }

    #[test]
    fn components_are_their_own_kind_unless_they_are_tests() {
        assert_eq!(file_kind("src/Cart.vue"), "component");
        assert_eq!(file_kind("tests/Cart.svelte"), "test");
    }

    #[test]
    fn scripts_are_told_apart_too() {
        assert_eq!(file_kind("a/run.bats"), "test");
        assert_eq!(file_kind("test/run.sh"), "test");
        assert_eq!(file_kind("bin/run"), "code");
        assert_eq!(file_kind("examples/run.sh"), "example");
    }
}
