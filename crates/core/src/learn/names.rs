//! What the names of modules and packages say: which part of the codebase a module is in, and which
//! part is named for a package.

use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn separator(lang: &str) -> char {
    match lang {
        "typescript" | "go" | "bash" => '/',
        _ => '.',
    }
}

/// The first part of a name.
pub(super) fn first(name: &str, sep: char) -> &str {
    name.split(sep).next().unwrap_or(name)
}

/// The parts one would name when asked what a codebase consists of: its modules by their first
/// name, or by more of it as long as most have that in common.
pub(super) fn areas<'t>(modules: &BTreeSet<&'t str>, sep: char) -> BTreeMap<&'t str, String> {
    let mut out: BTreeMap<&str, String> = BTreeMap::new();
    let mut prefix = String::new();
    loop {
        let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for m in modules {
            let Some(rest) = m.strip_prefix(&prefix) else {
                continue;
            };
            groups
                .entry(format!("{prefix}{}", first(rest, sep)))
                .or_default()
                .push(m);
        }
        let largest = groups.iter().max_by_key(|(_, ms)| ms.len());
        let largest = largest.map(|(g, ms)| (format!("{g}{sep}"), ms.len()));
        for (group, ms) in groups {
            for m in ms {
                out.insert(m, group.clone());
            }
        }
        match largest {
            Some((g, n)) if n * 10 >= modules.len() * 6 && n > 1 => prefix = g,
            _ => return out,
        }
    }
}

/// The words of a name, as the `word` fact has them, numbers aside.
pub(super) fn words(name: &str) -> Vec<String> {
    let mut out = grasp_link::words(name);
    out.retain(|w| !w.starts_with(|c: char| c.is_ascii_digit()));
    out
}

/// The part of the codebase that all of `importers` are in and that is named for `package`.
pub(super) fn named_for(package: &str, importers: &BTreeSet<&str>, sep: char) -> Option<String> {
    // Too many packages and modules have these in their names for them to mean anything.
    const VAGUE: [&str; 14] = [
        "api", "client", "com", "core", "github", "go", "io", "js", "lib", "node", "py", "python",
        "sdk", "utils",
    ];
    const SETTINGS: [&str; 5] = ["settings", "config", "dotenv", "env", "configuration"];
    let mut wanted = words(package);
    wanted.retain(|w| !VAGUE.contains(&w.as_str()));
    if wanted.iter().any(|w| SETTINGS.contains(&w.as_str())) {
        wanted.extend(SETTINGS.map(str::to_string));
    }
    let mut all = importers.iter().map(|m| m.split(sep));
    let mut common: Vec<&str> = all.next()?.collect();
    for parts in all {
        let same = common.iter().zip(parts).take_while(|(a, b)| *a == b);
        let n = same.count();
        common.truncate(n);
    }
    let named = |part: &&str| words(part).iter().any(|w| wanted.contains(w));
    let last = common.iter().rposition(named)?;
    Some(common[..=last].join(&sep.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_split_as_facts_have_them() {
        assert_eq!(words("RedisStore_v2"), ["redis", "store", "v"]);
        assert_eq!(words("next-auth"), ["next", "auth"]);
        assert_eq!(words("HTTPClient"), ["http", "client"]);
    }

    #[test]
    fn areas_start_where_modules_differ() {
        let modules = BTreeSet::from(["app.a.x", "app.a.y", "app.b", "app.c.z", "setup"]);
        let areas = areas(&modules, '.');
        let of = |m: &str| areas[m].as_str();
        assert_eq!(
            [of("app.a.x"), of("app.b"), of("setup")],
            ["app.a", "app.b", "setup"]
        );
    }

    #[test]
    fn a_gateway_is_named_for_its_package() {
        let of = |package: &str, importers: &[&str]| {
            named_for(package, &importers.iter().copied().collect(), '.')
        };
        assert_eq!(
            of("redis", &["app.redis.a", "app.redis.b"]),
            Some("app.redis".into())
        );
        assert_eq!(of("redis", &["app.redis.a", "app.jobs"]), None);
        assert_eq!(
            of("pydantic_settings", &["app.config"]),
            Some("app.config".into())
        );
        assert_eq!(of("api_client", &["app.client"]), None);
    }
}
