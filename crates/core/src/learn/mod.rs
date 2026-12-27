//! What a codebase already does without exception, found by asking it: which parts others are
//! built on, which packages are used in one place, how classes are named, and what only a few
//! modules do. `grasp init` writes it down as rules, so that it stays true.

pub(crate) mod example;
pub mod history;
mod write;

use crate::once::{Request, Table, ask};
use crate::packs;
use crate::rules;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use write::{Written, write};

const ASK: &str = include_str!("ask.lp");

/// More than this many of one kind is more than anyone reads.
const MOST: usize = 8;

type Set = BTreeSet<String>;

/// A part of the codebase that others are built on.
#[derive(Debug, PartialEq)]
pub struct Layer {
    pub area: String,
    pub lang: String,
    /// The areas it imports from.
    pub may: Vec<String>,
    /// How many areas import it.
    pub used_by: usize,
}

/// A package that is imported in one part of the codebase, which others go through.
#[derive(Debug, PartialEq)]
pub struct Gateway {
    pub package: String,
    pub lang: String,
    pub through: String,
    /// How many modules import that part.
    pub used_by: usize,
}

/// Classes whose names all end as their base class's do.
#[derive(Debug, PartialEq)]
pub struct Ending {
    pub base: String,
    pub word: String,
    pub lang: String,
    pub classes: usize,
}

/// Something that few modules do.
#[derive(Debug, PartialEq)]
pub struct Confined {
    pub what: String,
    pub lang: String,
    pub only_in: Vec<String>,
    /// Those of them with other modules below, such as the package at the root of a Go module.
    /// They are named without what is below, or the rule would allow it everywhere.
    pub alone: Vec<String>,
    /// How many modules of that language there are.
    pub of: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct Learned {
    pub layers: Vec<Layer>,
    pub gateways: Vec<Gateway>,
    pub endings: Vec<Ending>,
    pub confined: Vec<Confined>,
}

impl Learned {
    pub fn is_empty(&self) -> bool {
        *self == Learned::default()
    }
}

/// Ask the codebase at `root`, without the paths in `exclude`.
pub fn learn(root: &Path, exclude: &[String]) -> Result<Learned, String> {
    let mut text = vec![("ask.lp".to_string(), ASK.to_string())];
    let base = packs::base().map(|(path, rules)| (path.to_string(), rules.to_string()));
    text.extend(base);
    for (_, rule, rules) in write::CAPABILITIES {
        let doing = rules.lines().filter(|l| l.starts_with("doing("));
        let doing: Vec<&str> = doing.collect();
        text.push((format!("{rule}.lp"), doing.join("\n")));
    }
    let left_out = exclude.iter().map(|g| format!("exclude({g:?}).\n"));
    text.push(("exclude.lp".into(), left_out.collect()));
    let request = Request {
        root,
        head: None,
        base: None,
        facts: &[],
        scip: &[],
        examples: false,
        cache: None,
    };
    let asked = [
        ("own_module", 2),
        ("inside", 2),
        ("outside", 2),
        ("derived", 4),
        ("does", 2),
    ];
    let tables = ask(&rules::validate(text)?, &request, &asked)?;
    let [modules, inside, outside, derived, does] = tables
        .try_into()
        .map_err(|_| "a question was not answered".to_string())?;
    let code = Code::new(&modules, &inside);
    Ok(Learned {
        layers: code.layers(),
        gateways: code.gateways(&outside),
        endings: code.endings(&derived),
        confined: code.confined(&does),
    })
}

/// Which modules there are and which import which.
struct Code<'t> {
    /// Each module's language.
    lang: BTreeMap<&'t str, &'t str>,
    /// Each module's area.
    area: BTreeMap<&'t str, String>,
    inside: Vec<(&'t str, &'t str)>,
}

pub(crate) fn separator(lang: &str) -> char {
    match lang {
        "typescript" | "go" | "bash" => '/',
        _ => '.',
    }
}

/// The parts one would name when asked what a codebase consists of: its modules by their first
/// name, or by more of it as long as most have that in common.
fn areas<'t>(modules: &BTreeSet<&'t str>, sep: char) -> BTreeMap<&'t str, String> {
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
fn words(name: &str) -> Vec<String> {
    let mut out = grasp_link::words(name);
    out.retain(|w| !w.starts_with(|c: char| c.is_ascii_digit()));
    out
}

/// The part of the codebase that all of `importers` are in and that is named for `package`.
fn named_for(package: &str, importers: &BTreeSet<&str>, sep: char) -> Option<String> {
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

/// The first part of a name.
fn first(name: &str, sep: char) -> &str {
    name.split(sep).next().unwrap_or(name)
}

fn sorted(set: Set) -> Vec<String> {
    set.into_iter().collect()
}

impl<'t> Code<'t> {
    fn new(modules: &'t Table, inside: &'t Table) -> Code<'t> {
        let lang: BTreeMap<&str, &str> = modules.iter().map(|r| (&*r[0], &*r[1])).collect();
        let mut by_lang: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (m, l) in &lang {
            by_lang.entry(l).or_default().insert(m);
        }
        let area = by_lang.iter().flat_map(|(l, ms)| areas(ms, separator(l)));
        Code {
            area: area.collect(),
            inside: inside.iter().map(|r| (&*r[0], &*r[1])).collect(),
            lang,
        }
    }

    fn count(&self, lang: &str) -> usize {
        self.lang.values().filter(|l| **l == lang).count()
    }

    /// Whether naming `area` takes in everything below it and nothing beside it.
    fn is_part(&self, area: &str, lang: &str) -> bool {
        let below = format!("{area}{}", separator(lang));
        let has = self.lang.keys().filter(|m| m.starts_with(&below)).count();
        let own = self.area.values().filter(|a| *a == area).count();
        own >= has
    }

    /// Areas that many others import and that import next to none.
    fn layers(&self) -> Vec<Layer> {
        let mut to: BTreeMap<&str, (Set, usize)> = BTreeMap::new();
        let mut from: BTreeMap<&str, Set> = BTreeMap::new();
        for (m, n) in &self.inside {
            let (Some(a), Some(b)) = (self.area.get(m), self.area.get(n)) else {
                continue;
            };
            if a != b {
                let users = to.entry(b).or_default();
                users.0.insert(a.clone());
                users.1 += 1;
                from.entry(a).or_default().insert(b.clone());
            }
        }
        let mut out = vec![];
        for (area, (users, imports)) in to {
            let may = from.get(area).cloned().unwrap_or_default();
            let lang = self.area.iter().find(|(_, a)| *a == area);
            let lang = lang.map_or("", |(m, _)| self.lang[m]);
            // Few imports, all from what is as basic: it may not import what imports it.
            let basic = users.len() >= 4 && may.len() * 4 <= users.len() && imports >= 8;
            let parts = || {
                may.iter()
                    .chain([&area.to_string()])
                    .all(|a| self.is_part(a, lang))
            };
            if basic && may.is_disjoint(&users) && parts() {
                out.push(Layer {
                    area: area.into(),
                    lang: lang.into(),
                    may: sorted(may),
                    used_by: users.len(),
                });
            }
        }
        out.sort_by_key(|l| std::cmp::Reverse(l.used_by));
        out
    }

    /// Whether `package` is a module here or has some below it.
    fn is_within(&self, package: &str, sep: char) -> bool {
        let below = format!("{package}{sep}");
        let mut from = self.lang.range(&*below..);
        let next = from.next().is_some_and(|(m, _)| m.starts_with(&below));
        next || self.lang.contains_key(package)
    }

    /// Packages that are imported only by a part named for them, which others go through.
    fn gateways(&self, outside: &'t Table) -> Vec<Gateway> {
        let mut by: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
        for r in outside.iter().filter(|r| !r[1].starts_with('_')) {
            if let Some(lang) = self.lang.get(&*r[0]) {
                by.entry((lang, &r[1])).or_default().insert(&r[0]);
            }
        }
        // A Go module's packages begin with its name, unless that is a host that others are on too.
        let own = self.lang.iter().map(|(m, l)| first(m, separator(l)));
        let own: BTreeSet<&str> = own.filter(|name| !name.contains('.')).collect();
        let mut out = vec![];
        for ((lang, package), importers) in by {
            let sep = separator(lang);
            if own.contains(first(package, sep)) || self.is_within(package, sep) {
                continue;
            }
            let Some(through) = named_for(package, &importers, sep) else {
                continue;
            };
            let below = format!("{through}{sep}");
            let inside = |m: &str| m == through || m.starts_with(&below);
            let users = self.inside.iter().filter(|(m, n)| inside(n) && !inside(m));
            let users: BTreeSet<&str> = users.map(|(m, _)| *m).collect();
            let areas: BTreeSet<&String> = users.iter().filter_map(|m| self.area.get(m)).collect();
            if users.len() >= 3 && areas.len() >= 2 {
                out.push(Gateway {
                    package: package.into(),
                    lang: lang.into(),
                    used_by: users.len(),
                    through,
                });
            }
        }
        out.sort_by_key(|g| std::cmp::Reverse(g.used_by));
        out.truncate(MOST);
        out
    }

    /// Base classes with a word in their name that ends the name of every class made from them.
    fn endings(&self, derived: &'t Table) -> Vec<Ending> {
        let mut by_base: BTreeMap<&str, BTreeMap<&str, BTreeSet<&str>>> = BTreeMap::new();
        let mut langs: BTreeMap<&str, &str> = BTreeMap::new();
        for r in derived {
            let words = by_base.entry(&r[1]).or_default();
            words.entry(&r[2]).or_default().insert(&r[0]);
            langs.insert(&r[1], self.lang.get(&*r[3]).copied().unwrap_or_default());
        }
        let mut found = vec![];
        for (base, by_word) in by_base {
            let all: usize = by_word.values().map(BTreeSet::len).sum();
            let name = base.rsplit(['.', '/']).next().unwrap_or(base);
            let words = words(name);
            let most = by_word.into_iter().max_by_key(|(_, cs)| cs.len());
            if let Some((word, cs)) = most
                && cs.len() >= 8
                && cs.len() * 20 >= all * 19
                && words.iter().any(|w| w == word)
            {
                found.push((base, word, cs));
            }
        }
        found.sort_by_key(|(_, _, cs)| std::cmp::Reverse(cs.len()));
        // A mixin of classes that the rule for their main base already names says nothing new.
        let mut named: BTreeSet<&str> = BTreeSet::new();
        let mut out = vec![];
        for (base, word, cs) in found {
            if cs.intersection(&named).count() * 2 < cs.len() && out.len() < MOST {
                out.push(Ending {
                    base: base.into(),
                    word: word.into(),
                    lang: langs[base].into(),
                    classes: cs.len(),
                });
                named.extend(cs);
            }
        }
        out
    }

    fn confined(&self, does: &'t Table) -> Vec<Confined> {
        // To start programs and to print is all that a shell script does.
        let langs = self.lang.values().copied().filter(|l| *l != "bash");
        let langs: BTreeSet<&str> = langs.collect();
        let mut out = vec![];
        for (what, ..) in write::CAPABILITIES {
            for lang in &langs {
                let by = does.iter().filter(|r| r[1] == what);
                let by = by.filter(|r| self.lang.get(&*r[0]) == Some(lang));
                let by: Set = by.map(|r| r[0].clone()).collect();
                let of = self.count(lang);
                // Where nothing reads the environment, nobody decided so.
                let decided = !by.is_empty() || what != "env";
                if of >= 30 && by.len() * 25 <= of && by.len() <= 5 && decided {
                    let has_below = |a: &&String| {
                        let below = format!("{a}{}", separator(lang));
                        self.lang.keys().any(|m| m.starts_with(&below))
                    };
                    out.push(Confined {
                        alone: by.iter().filter(has_below).cloned().collect(),
                        what: what.into(),
                        lang: lang.to_string(),
                        only_in: sorted(by),
                        of,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Table {
        let row = |r: &&[&str]| r.iter().map(|s| s.to_string()).collect();
        rows.iter().map(row).collect()
    }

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

    #[test]
    fn what_most_import_and_imports_nothing_is_a_layer() {
        let names = ["a", "b", "c", "d", "e"];
        let files: Vec<String> = names
            .iter()
            .flat_map(|n| [1, 2].map(|i| format!("{n}.m{i}")))
            .collect();
        let modules: Table = files
            .iter()
            .map(|f| vec![f.clone(), "python".into()])
            .collect();
        // All others import `a`, and `b` imports `c`.
        let mut inside: Table = files
            .iter()
            .skip(2)
            .map(|f| vec![f.clone(), "a.m1".into()])
            .collect();
        inside.push(vec!["b.m1".into(), "c.m1".into()]);
        let layers = Code::new(&modules, &inside).layers();
        let found: Vec<_> = layers
            .iter()
            .map(|l| (&*l.area, l.used_by, l.may.len()))
            .collect();
        assert_eq!(found, [("a", 4, 0)]);
        inside.push(vec!["a.m2".into(), "b.m1".into()]);
        assert_eq!(Code::new(&modules, &inside).layers(), []);
    }

    #[test]
    fn class_names_end_alike_when_nearly_all_do() {
        let modules = table(&[&["m", "python"]]);
        let class = |n: usize, word: &str| {
            [
                format!("m.C{n}"),
                "m.BaseError".into(),
                word.into(),
                "m".into(),
            ]
            .to_vec()
        };
        let mut derived: Table = (0..20).map(|n| class(n, "error")).collect();
        let endings = Code::new(&modules, &vec![]).endings(&derived);
        assert_eq!((&*endings[0].word, endings[0].classes), ("error", 20));
        derived.extend((20..23).map(|n| class(n, "problem")));
        assert_eq!(Code::new(&modules, &vec![]).endings(&derived), []);
    }

    #[test]
    fn few_doing_something_is_a_convention_only_among_many() {
        let does = table(&[&["m0", "process"]]);
        let modules = |n: usize| -> Table {
            (0..n)
                .map(|i| vec![format!("m{i}"), "go".to_string()])
                .collect()
        };
        let kept = |n: usize| Code::new(&modules(n), &vec![]).confined(&does).len();
        // Nobody prints either; the environment is not read, which says nothing.
        assert_eq!([kept(10), kept(40)], [0, 2]);
    }
}
