//! Which language a file is written in. Its extension says so, or for a file without one how it
//! begins: `#!/bin/bash` makes `bin/deploy` a shell script.

use grasp_ir::interpreter;

/// As much of the start of a file as is read to tell.
pub const HEAD: usize = 256;

/// The language a file's extension stands for.
pub fn named(path: &str) -> Option<&'static str> {
    if path.ends_with(".py") {
        Some("python")
    } else if path.ends_with(".rs") {
        Some("rust")
    } else if path.ends_with(".go") {
        Some("go")
    } else if grasp_typescript::is_source(path) {
        Some("typescript")
    } else if grasp_bash::is_source(path) {
        Some("bash")
    } else {
        None
    }
}

/// Whether only its content can tell what the file is.
pub fn is_unnamed(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    !name.trim_start_matches('.').contains('.')
}

/// The language of the file at `path`, which begins with `head`. None when it is no source file.
pub fn language(path: &str, head: &[u8]) -> Option<&'static str> {
    named(path).or_else(|| is_unnamed(path).then(|| script(head)).flatten())
}

/// What a script is written in, by its first line.
fn script(head: &[u8]) -> Option<&'static str> {
    let head = String::from_utf8_lossy(&head[..head.len().min(HEAD)]);
    if grasp_bash::is_script(&head) {
        return Some("bash");
    }
    let name = interpreter(head.lines().next()?.strip_prefix("#!")?);
    match name.trim_end_matches(|c: char| c == '.' || c.is_ascii_digit()) {
        // What Python 2 runs is another language by now.
        _ if name.starts_with("python2") => None,
        "python" | "pypy" | "uv" => Some("python"),
        "node" | "nodejs" | "bun" | "deno" | "tsx" | "ts-node" => Some("typescript"),
        _ => None,
    }
}

/// The names that a rule's `applies` may mean the file by: its path and, as `*.sh` is how rules
/// say shell scripts, the same with the extension it does without.
pub fn known_as(path: &str, head: &[u8]) -> Vec<String> {
    let mut out = vec![path.to_string()];
    let extension = match language(path, head) {
        Some("bash") => ".sh",
        Some("python") => ".py",
        Some("typescript") => ".js",
        _ => return out,
    };
    if is_unnamed(path) {
        out.push(format!("{path}{extension}"));
    }
    out
}

/// Globs for the files of a language, for a rule's `applies`.
pub fn globs(lang: &str) -> &'static [&'static str] {
    match lang {
        "python" => &["*.py"],
        "rust" => &["*.rs"],
        "go" => &["*.go"],
        "bash" => &["*.sh", "*.bash", "*.bats"],
        "typescript" => &[
            "*.ts", "*.tsx", "*.mts", "*.cts", "*.js", "*.jsx", "*.mjs", "*.cjs",
        ],
        _ => &["*"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_an_extension_is_what_its_first_line_says() {
        let cases = [
            ("#!/bin/bash\n", Some("bash")),
            ("#!/usr/bin/env -S bash -e\n", Some("bash")),
            ("# shellcheck shell=bash\n", Some("bash")),
            ("#!/usr/bin/env python3\nimport os\n", Some("python")),
            ("#!/usr/bin/python3.11 -u\n", Some("python")),
            ("#!/usr/bin/env -S uv run --script\n", Some("python")),
            ("#!/usr/bin/python2.7\n", None),
            ("#!/usr/bin/env node\n", Some("typescript")),
            ("#!/usr/bin/env zsh\n", None),
            ("#!/usr/bin/perl\n", None),
            ("MIT License\n", None),
            ("", None),
        ];
        for (head, want) in cases {
            assert_eq!(language("bin/run", head.as_bytes()), want, "{head}");
            assert_eq!(language("bin/run.txt", head.as_bytes()), None, "{head}");
            assert_eq!(language("run.go", head.as_bytes()), Some("go"), "{head}");
        }
    }

    #[test]
    fn a_script_is_also_known_by_the_extension_it_has_not() {
        let bash = b"#!/bin/bash\n";
        assert_eq!(known_as("bin/run", bash), ["bin/run", "bin/run.sh"]);
        assert_eq!(known_as("bin/run.bash", bash), ["bin/run.bash"]);
        assert_eq!(known_as("LICENSE", b"MIT"), ["LICENSE"]);
    }
}
