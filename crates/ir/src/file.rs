//! What a source file says of itself, by its name and its first lines.

/// What a file is for, by where it is and what it is called: `test`, `example` or `code`.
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
    let mut kind = "code";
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

/// What the first line of a source file says is to run it, without the `#!`.
pub fn shebang(src: &[u8]) -> Option<String> {
    let line = src.strip_prefix(b"#!")?.split(|&c| c == b'\n').next()?;
    Some(String::from_utf8_lossy(line).trim().to_string())
}

/// The program that a first line names, without where it is and what it is given:
/// `/usr/bin/env -S bash -e` is `bash`.
pub fn interpreter(shebang: &str) -> &str {
    let is_env = |w: &&str| w.ends_with("/env") || w.starts_with('-') || w.contains('=');
    let mut words = shebang.split_whitespace().skip_while(is_env);
    let path = words.next().unwrap_or("");
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether the leading lines of a source file mark it as generated code.
pub fn is_generated(src: &[u8]) -> bool {
    let head = &src[..src.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    text.lines().take(15).any(|l| {
        let lower = l.to_ascii_lowercase();
        lower.contains("@generated")
            || (lower.contains("code generated") && lower.contains("do not edit"))
            || lower.contains("auto-generated")
            || lower.contains("do not edit manually")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_names_a_program() {
        let runs = |src: &[u8]| shebang(src).map(|s| interpreter(&s).to_string());
        assert_eq!(runs(b"#!/bin/sh -e\nx"), Some("sh".into()));
        assert_eq!(runs(b"#! /usr/bin/env A=1 bash\r\n"), Some("bash".into()));
        assert_eq!(
            runs(b"#!/usr/bin/env -S python3 -u"),
            Some("python3".into())
        );
        assert_eq!(runs(b"#!"), Some(String::new()));
        assert_eq!(runs(b"# a comment"), None);
    }

    #[test]
    fn tests_are_known_by_where_they_are() {
        assert_eq!(file_kind("a/run.bats"), "test");
        assert_eq!(file_kind("test/run.sh"), "test");
        assert_eq!(file_kind("bin/run"), "code");
        assert_eq!(file_kind("examples/run.sh"), "example");
    }
}
