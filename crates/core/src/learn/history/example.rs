//! Small codebases that break or keep a suggested rule, and whether the rule tells them apart.

use super::mine::left_out;
use super::{Habit, Instead, Suggestion, rule};
use crate::check::Session;
use crate::learn::example::{Example, Tree};
use crate::rules::{self, RuleSet};
use crate::source::Files;
use std::path::Path;

/// The module and what is in it, of the full name of a function.
fn split<'n>(name: &'n str, lang: &str) -> (&'n str, &'n str) {
    if lang == "bash" {
        // `lib/log.sh.say`, or a command.
        let of_script = name
            .rsplit_once('.')
            .filter(|(module, _)| module.contains('.'));
        return of_script.unwrap_or(("", name));
    }
    let start = match lang {
        // `github.com/a/b.F`: what comes before the last slash is no part of a name.
        "go" | "typescript" => name.rfind('/').map_or(0, |i| i + 1),
        _ => 0,
    };
    let dot = name[start..].find('.').map(|i| start + i);
    dot.map_or((name, ""), |i| (&name[..i], &name[i + 1..]))
}

/// Ways to write a module that calls `name` with `args`. Which one works depends on what it is.
fn calls(name: &str, args: &str, lang: &str) -> Vec<String> {
    let (module, rest) = split(name, lang);
    match lang {
        "python" if module == "builtins" => vec![format!("{rest}({args})")],
        "python" => vec![format!("import {module}\n\n{name}({args})")],
        "typescript" => [module.to_string(), format!("./{module}")]
            .map(|from| format!("import * as it from \"{from}\";\n\nit.{rest}({args});"))
            .into(),
        "go" => vec![format!(
            "import it \"{module}\"\n\nfunc Run() {{\n\tit.{rest}({args})\n}}"
        )],
        "bash" if module.is_empty() => vec![format!("{name} {args}")],
        "bash" => vec![format!("source \"{module}\"\n{rest} {args}")],
        _ => {
            let path = name.replace('.', "::");
            let of_std = path.strip_prefix("std::").unwrap_or(&path);
            [format!("{path}({args})"), format!("{of_std}!({args})")]
                .map(|call| format!("pub fn run() {{\n    {call};\n}}"))
                .into()
        }
    }
}

/// A module that has nothing to do with it.
fn plain(lang: &str) -> &'static str {
    match lang {
        "python" => "x = 1",
        "typescript" => "export const x = 1;",
        "go" => "const X = 1",
        "bash" => "x=1",
        _ => "pub const X: u8 = 1;",
    }
}

/// Ways to break the rule.
fn breaking(s: &Suggestion, tree: &Tree, module: &str) -> Vec<String> {
    match &s.habit {
        Habit::Call(x) | Habit::Without(x, _) => calls(x, "", &s.lang),
        Habit::Member(x, name) if s.lang == "typescript" => vec![format!("{x}.{name}();")],
        Habit::Member(x, name) => calls(&format!("{x}.{name}"), "", &s.lang),
        Habit::Import(x) => vec![tree.import(module, x, true)],
    }
}

/// Ways to do it as the corrected code does.
fn keeping(s: &Suggestion, tree: &Tree, module: &str) -> Vec<String> {
    match (&s.habit, &s.instead) {
        (Habit::Without(x, a), _) => calls(x, &format!("{a}=1"), &s.lang),
        (_, Some(Instead::Call(x))) => calls(x, "", &s.lang),
        (_, Some(Instead::Module(x))) => vec![tree.import(module, x, false)],
        (_, Some(Instead::Package(x))) => vec![tree.import(module, x, true)],
        (_, None) => vec![plain(&s.lang).into()],
    }
}

/// A module that is not among those that may go on. A Go module has one name, so all of an example
/// has to be in it.
fn feature(s: &Suggestion) -> String {
    let host = s.only_in.first().and_then(|m| m.split('/').next());
    match (&*s.lang, host) {
        ("go", Some(host)) => format!("{host}/a_feature"),
        ("go", None) => "example.com/a_feature".into(),
        _ => "a_feature".into(),
    }
}

/// Whether the example in `files` breaks rule `id`.
fn breaks(rules: &RuleSet, id: &str, files: &[Example]) -> Result<bool, String> {
    let inside = |path: &str| path.splitn(3, '/').nth(2).unwrap_or(path).to_string();
    let files: Files = files
        .iter()
        .map(|(path, text)| (inside(path), text.clone().into_bytes()))
        .collect();
    let mut session = Session::with_files(rules.clone(), Path::new("."), None)?;
    let found = session.check_files(files, false)?;
    Ok(found.violations.iter().any(|f| f.rule == id))
}

/// Whether rule `id` finds the bad example and not the good one.
pub(super) fn holds(rules: &RuleSet, id: &str, examples: &[Example]) -> Result<bool, String> {
    let of = |case: &str| -> Vec<Example> {
        let dir = format!("{id}/{case}-");
        let own = examples.iter().filter(|(path, _)| path.starts_with(&dir));
        own.cloned().collect()
    };
    let (good, bad) = (of("good"), of("bad"));
    Ok(!good.is_empty() && breaks(rules, id, &bad)? && !breaks(rules, id, &good)?)
}

/// A good and a bad example that the rule tells apart, if there are any this simple.
pub(super) fn examples(s: &Suggestion) -> Option<Vec<Example>> {
    let rules = rules::validate(vec![("rule.lp".into(), rule::text(s)), left_out(&[])]).ok()?;
    let module = feature(s);
    let tree = |case: &str| Tree::new(&s.id, case, &s.lang);
    let files = |case: &str, code: &str| {
        let mut t = tree(case);
        t.module(&module, code);
        t.files
    };
    let bad = breaking(s, &tree("bad"), &module)
        .into_iter()
        .map(|code| (files("bad", &code), code))
        .find(|(bad, _)| breaks(&rules, &s.id, bad) == Ok(true));
    let (bad, code) = bad?;
    // Where it is allowed, the same code is fine.
    let allowed = |t: &mut Tree| {
        if let Some(place) = s.only_in.first().filter(|_| !code.contains("\"./")) {
            t.module(place, &code);
        }
    };
    let good = keeping(s, &tree("good"), &module).into_iter().map(|code| {
        let mut t = tree("good");
        allowed(&mut t);
        t.module(&module, &code);
        t.files
    });
    good.map(|good| [good, bad.clone()].concat())
        .find(|both| holds(&rules, &s.id, both) == Ok(true))
}
