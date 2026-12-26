//! The package an import takes something from, as its package manager names it.

/// Hosts whose packages are `host/owner/name`; elsewhere in Go they are `host/name`.
const FORGES: [&str; 4] = ["github.com", "gitlab.com", "bitbucket.org", "golang.org"];

/// The first `n` parts of `path`.
fn head(path: &str, sep: char, n: usize) -> &str {
    let end = path.match_indices(sep).nth(n - 1).map(|(i, _)| i);
    &path[..end.unwrap_or(path.len())]
}

/// The package that `source`, what an import statement of `module` names, is in or below: `lodash` for
/// `lodash/get`. For a standard library it is the part in question: `os/exec`, `std.process`.
pub(crate) fn package<'s>(lang: &str, module: &str, source: &'s str) -> Option<&'s str> {
    let found = match lang {
        "go" => {
            let host = head(source, '/', 1);
            let n = match host.contains('.') {
                false => return Some(source),
                true if FORGES.contains(&host) => 3,
                true => 2,
            };
            // `/v2` is part of a module's name.
            let next = head(source, '/', n + 1);
            let version = next.rsplit("/v").next().unwrap_or_default();
            match next.contains("/v") && version.parse::<u32>().is_ok() {
                true => next,
                false => head(source, '/', n),
            }
        }
        "typescript" => {
            let source = source.strip_prefix("node:").unwrap_or(source);
            let scoped = source.starts_with('@');
            if source.starts_with('.') || source.starts_with("@/") {
                return None;
            }
            // `./style.css` of `web/page` is `web/style.css` here: a file, if not one grasp reads.
            if source.contains('/') && head(source, '/', 1) == head(module, '/', 1) {
                return None;
            }
            head(source, '/', 1 + usize::from(scoped))
        }
        "rust" => {
            let top = head(source, '.', 1);
            let own = ["std", "core", "alloc"].contains(&top);
            head(source, '.', 1 + usize::from(own))
        }
        // Scripts source files, not packages.
        "bash" => return None,
        _ => head(source, '.', 1),
    };
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::package;

    #[test]
    fn packages_are_named_as_their_manager_does() {
        for (lang, source, want) in [
            ("python", "requests.adapters", Some("requests")),
            ("typescript", "lodash/get", Some("lodash")),
            (
                "typescript",
                "@aws-sdk/client-s3/x",
                Some("@aws-sdk/client-s3"),
            ),
            ("typescript", "node:fs/promises", Some("fs")),
            ("typescript", "@/lib/db", None),
            ("typescript", "web/style.css", None),
            ("typescript", "web", Some("web")),
            ("rust", "serde.de", Some("serde")),
            ("rust", "std.process.Command", Some("std.process")),
            ("bash", "lib/log.sh", None),
            ("go", "os/exec", Some("os/exec")),
            ("go", "github.com/a/b/c", Some("github.com/a/b")),
            ("go", "github.com/a/b/v2/c", Some("github.com/a/b/v2")),
            ("go", "go.uber.org/zap/zapcore", Some("go.uber.org/zap")),
        ] {
            assert_eq!(package(lang, "web/page", source), want, "{source}");
        }
    }
}
