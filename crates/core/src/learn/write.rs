//! What was learned as rules: the facts, each with what speaks for it, and the rules that read
//! them.

use super::example::{self, Example};
use super::{Confined, Ending, Gateway, Layer, Learned};
use crate::language::globs;
use crate::style::count;
use std::collections::BTreeSet;
use std::fmt::Write;

const LAYERS: &str = include_str!("rules/layers.lp");
const GATEWAYS: &str = include_str!("rules/gateways.lp");
const CLASS_NAMES: &str = include_str!("rules/class-names.lp");
const CONFINED: &str = include_str!("rules/confined.lp");

/// What may be confined to a few modules: its name in the facts, the rule's, and the rule.
pub(super) const CAPABILITIES: [(&str, &str, &str); 3] = [
    ("process", "processes", include_str!("rules/processes.lp")),
    ("env", "env-access", include_str!("rules/env-access.lp")),
    ("print", "prints", include_str!("rules/prints.lp")),
];

const HEAD: &str = "\
% Conventions this code already follows, found by `grasp init`. They are yours now: change what is
% wrong, delete what does not matter.
";

/// What the rules about capabilities share.
const MAY_DO: &str = "
% kept(What, Language): only the parts in only_in(What, Part) do it, each with all below it, and
% the modules in only_at(What, Module), without what is below.
may_do(M, What) :- only_in(What, A), within(M, A).
may_do(M, What) :- only_at(What, M).
only_in(\"nothing\", \"nowhere\").
only_at(\"nothing\", \"nowhere\").
";

/// A learned rule: its id, and in a few words what it holds.
pub struct Summary {
    pub rule: &'static str,
    pub says: String,
}

/// The files that make rules of what was learned, with what each rule says.
pub struct Written {
    pub rules: String,
    pub examples: Vec<Example>,
    pub summary: Vec<Summary>,
}

fn quoted(s: &str) -> String {
    grasp_link::q(s)
}

/// `text` with `rule` said to apply to files of these languages, not to all: an agent that reads the
/// rules for a Go file has no use for what holds in TypeScript.
fn for_languages<'l>(rule: &str, text: &str, langs: impl Iterator<Item = &'l String>) -> String {
    let langs: BTreeSet<&String> = langs.collect();
    let globs = langs.into_iter().flat_map(|l| globs(l));
    let applies = |glob: &str| format!("applies({}, {}).\n", quoted(rule), quoted(glob));
    text.replacen(
        &applies("*"),
        &globs.map(|g| applies(g)).collect::<String>(),
        1,
    )
}

/// `a, b and 3 more`.
fn some(names: &[&str]) -> String {
    const SHOWN: usize = 3;
    let shown = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

impl Written {
    fn add(&mut self, rule: &'static str, says: String, facts: &str, text: &str, guide: String) {
        // Carry the same evidence into spec, check, MCP and SARIF. Escape names as LP strings.
        let start = format!("fix({}, \"", quoted(rule));
        let prefix = quoted(&format!("Here, {guide}. "));
        let text = text.replacen(
            &start,
            &format!("{start}{}", &prefix[1..prefix.len() - 1]),
            1,
        );
        let _ = write!(self.rules, "\n{facts}\n{text}");
        self.summary.push(Summary { rule, says });
    }

    fn confined(&mut self, rule: &'static str, text: &str, what: &str, found: &[&Confined]) {
        let mut facts = String::new();
        for c in found {
            let of = count(c.of, "module");
            let _ = writeln!(
                facts,
                "kept({}, {}).  % {} of {of} do it",
                quoted(what),
                c.lang,
                c.only_in.len()
            );
            for m in &c.only_in {
                let fact = match c.alone.contains(m) {
                    true => "only_at",
                    false => "only_in",
                };
                let _ = writeln!(facts, "{fact}({}, {}).", quoted(what), quoted(m));
            }
        }
        let places: Vec<&str> = found
            .iter()
            .flat_map(|c| c.only_in.iter().map(String::as_str))
            .collect();
        let says = match places.is_empty() {
            true => "nowhere".to_string(),
            false => format!("only in {}", some(&places)),
        };
        let rest = CONFINED.replace("RULE", rule).replace("WHAT", what);
        let action = match what {
            "env" => "read environment variables",
            "process" => "start processes",
            _ => "print",
        };
        let guide = found
            .iter()
            .map(|c| {
                if c.only_in.is_empty() {
                    format!("no {} module does this", c.lang)
                } else {
                    format!(
                        "{action} only in {} ({} of {} {} modules)",
                        c.only_in.join(", "),
                        c.only_in.len(),
                        c.of,
                        c.lang
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        let text = for_languages(rule, text, found.iter().map(|c| &c.lang));
        self.add(rule, says, &facts, &format!("{text}\n{rest}"), guide);
    }
}

impl Written {
    fn layers(&mut self, layers: &[Layer]) {
        let Some(first) = layers.first() else {
            return;
        };
        let mut facts = String::from("% may_import: what it imports today.\n");
        for x in layers {
            let (area, n) = (quoted(&x.area), x.used_by);
            let _ = writeln!(facts, "foundation({area}).  % {n} other parts import it");
            for b in &x.may {
                let _ = writeln!(facts, "may_import({area}, {}).", quoted(b));
            }
        }
        if layers.iter().all(|x| x.may.is_empty()) {
            facts.push_str("may_import(A, A) :- foundation(A).\n");
        }
        let names: Vec<&str> = layers.iter().map(|x| x.area.as_str()).collect();
        let says = match names.as_slice() {
            [one] => format!("{one} imports nothing built on it"),
            _ => format!("{} import nothing built on them", some(&names)),
        };
        let paths = layers
            .iter()
            .map(|x| {
                let mut allowed = vec![x.area.clone()];
                allowed.extend(x.may.clone());
                format!(
                    "{} imports local code only from {}",
                    x.area,
                    allowed.join(", ")
                )
            })
            .collect::<Vec<_>>();
        let text = for_languages("layers", LAYERS, layers.iter().map(|x| &x.lang));
        self.add("layers", says, &facts, &text, paths.join(". "));
        self.examples.extend(example::layer(first));
    }

    fn gateways(&mut self, gateways: &[Gateway]) {
        let Some(first) = gateways.first() else {
            return;
        };
        let (mut facts, mut names) = (String::new(), vec![]);
        for x in gateways {
            let (package, through) = (quoted(&x.package), quoted(&x.through));
            let users = count(x.used_by, "other module");
            let _ = writeln!(
                facts,
                "gateway({package}, {through}).  % {users} go through it"
            );
            names.push(format!("{} only in {}", x.package, x.through));
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let text = for_languages("gateways", GATEWAYS, gateways.iter().map(|x| &x.lang));
        self.add(
            "gateways",
            some(&names),
            &facts,
            &text,
            format!("import {}", names.join(", ")),
        );
        self.examples.extend(example::gateway(first));
    }

    fn endings(&mut self, endings: &[Ending]) {
        let Some(first) = endings.first() else {
            return;
        };
        let (mut facts, mut names) = (String::new(), vec![]);
        for x in endings {
            let (base, word) = (quoted(&x.base), quoted(&x.word));
            let classes = count(x.classes, "class");
            let _ = writeln!(facts, "ends_with({base}, {word}).  % {classes}");
            let name = format!("...{}", example::capital(&x.word));
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let guide = endings
            .iter()
            .map(|x| {
                format!(
                    "end subclasses of {} with {}",
                    x.base,
                    example::capital(&x.word)
                )
            })
            .collect::<Vec<_>>();
        let text = for_languages("class-names", CLASS_NAMES, endings.iter().map(|x| &x.lang));
        self.add("class-names", some(&names), &facts, &text, guide.join("; "));
        self.examples.extend(example::ending(first));
    }
}

/// Text for `.grasp/learned.lp`, with an example of each rule kept and broken.
pub fn write(l: &Learned) -> Written {
    let mut out = Written {
        rules: HEAD.into(),
        examples: vec![],
        summary: vec![],
    };
    out.layers(&l.layers);
    out.gateways(&l.gateways);
    out.endings(&l.endings);
    if !l.confined.is_empty() {
        out.rules.push_str(MAY_DO);
    }
    for (what, rule, text) in CAPABILITIES {
        let found: Vec<&Confined> = l.confined.iter().filter(|c| c.what == what).collect();
        if let Some(first) = found.first() {
            out.confined(rule, text, what, &found);
            out.examples.extend(example::confined(rule, first));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learned_fixes_name_the_places_and_patterns_a_contributor_can_use() {
        let lang = "python".to_owned();
        let learned = Learned {
            layers: vec![Layer {
                lang: lang.clone(),
                area: "domain".into(),
                may: vec!["model".into()],
                used_by: 5,
            }],
            gateways: vec![Gateway {
                lang: lang.clone(),
                package: "redis".into(),
                through: "app.redis_store".into(),
                used_by: 3,
            }],
            endings: vec![Ending {
                lang: lang.clone(),
                base: "app.BaseEvent".into(),
                word: "event".into(),
                classes: 10,
            }],
            confined: vec![Confined {
                lang,
                what: "env".into(),
                only_in: vec!["app.settings".into()],
                alone: vec![],
                of: 23,
            }],
        };
        let rules = write(&learned).rules;
        let fixes: Vec<_> = rules
            .lines()
            .filter(|line| line.starts_with("fix("))
            .collect();
        for guide in [
            "domain imports local code only from domain, model",
            "import redis only in app.redis_store",
            "end subclasses of app.BaseEvent with Event",
            "read environment variables only in app.settings (1 of 23 python modules)",
        ] {
            assert!(fixes.iter().any(|row| row.contains(guide)), "{fixes:?}");
        }
    }
}
