//! What a suggestion reads like as a rule.

use super::{Habit, Instead, Suggestion};
use crate::history::Commit;
use crate::style::{count, listed};
use grasp_link::q;
use std::collections::BTreeSet;
use std::fmt::Write;

/// Corrections named in the rule file.
const SHOWN: usize = 5;

/// Lower-case words with dashes between them.
fn slug(name: &str) -> String {
    let words = name.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join("-").to_lowercase()
}

/// The last two parts of a name: `requests.get` of `a.b.requests.get`.
fn short(name: &str) -> &str {
    let mut dots = name.rmatch_indices(['.', '/']);
    let start = dots.nth(1).map_or(0, |(i, _)| i + 1);
    &name[start..]
}

/// A name for the rule that is not one of `taken`.
pub(super) fn name(s: &Suggestion, taken: &BTreeSet<String>) -> String {
    let gone = s.instead.is_some() || s.only_in.is_empty();
    let of = |cut: fn(&str) -> &str| match &s.habit {
        Habit::Call(x) if gone => format!("no-{}", slug(cut(x))),
        Habit::Call(x) => format!("confined-{}", slug(cut(x))),
        Habit::Member(x, name) => format!("no-{}-{}", slug(x), slug(name)),
        Habit::Import(x) if gone => format!("no-import-{}", slug(x)),
        Habit::Import(x) => format!("confined-import-{}", slug(x)),
        Habit::Without(x, a) => format!("{}-needs-{}", slug(cut(x)), slug(a)),
    };
    let names = [of(short), of(|x| x), format!("{}-{}", of(|x| x), s.lang)];
    let mut numbered = (2..).map(|n| format!("{}-{n}", names[2]));
    let free = names.iter().find(|n| !taken.contains(*n)).cloned();
    free.or_else(|| numbered.find(|n| !taken.contains(n)))
        .unwrap_or_default()
}

/// What was corrected, as people write it.
pub(super) fn habit(h: &Habit) -> String {
    match h {
        Habit::Call(x) => x.strip_prefix("builtins.").unwrap_or(x).into(),
        Habit::Member(x, name) => format!("{x}.{name}"),
        Habit::Import(x) => x.clone(),
        Habit::Without(x, a) => format!("{x} without {a}"),
    }
}

pub(super) fn title(s: &Suggestion) -> String {
    let what = habit(&s.habit);
    let places = listed(&s.only_in);
    match (&s.habit, &s.instead) {
        (Habit::Without(call, a), _) => format!("Calls of {call} pass {a}"),
        (Habit::Import(_), Some(i)) => format!("Import {}, not {what}", i.name()),
        (_, Some(Instead::Call(i))) => format!("Call {i}, not {what}"),
        (_, Some(i)) => format!("Use {}, not {what}", i.name()),
        (Habit::Import(_), None) if places.is_empty() => format!("{what} is no longer imported"),
        (Habit::Import(_), None) => format!("{what} is imported only in {places}"),
        (_, None) if places.is_empty() => format!("{what} is no longer called"),
        (_, None) => format!("{what} is called only in {places}"),
    }
}

fn why(s: &Suggestion) -> String {
    let places = count(s.places.len(), "place");
    let commits = count(s.commits().len(), "commit");
    format!("{commits} corrected this in {places}. Written again, it has to be corrected again.")
}

fn fix(s: &Suggestion) -> String {
    let places = listed(&s.only_in);
    match (&s.habit, &s.instead) {
        (Habit::Without(call, a), _) => format!("Pass {a} when you call {call}."),
        (_, Some(Instead::Call(i))) => format!("Call {i} instead."),
        (_, Some(Instead::Package(i))) => format!("Import {i} instead."),
        (_, Some(Instead::Module(i))) => {
            format!("Use what is in {i}, and add there what is missing.")
        }
        (_, None) if places.is_empty() => {
            "Do without it, as the code that was corrected does now.".into()
        }
        (_, None) => format!("Go through {places}, and add there what is missing."),
    }
}

/// Globs for the files of a language.
fn globs(lang: &str) -> &'static [&'static str] {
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

/// What the rule finds, before where it is allowed.
fn finds(s: &Suggestion) -> (String, &'static str) {
    let call = "call(at(P,L,K), O, _, _)";
    match &s.habit {
        Habit::Call(x) => (format!("target(at(P,L,K), {}), {call}", q(x)), "O"),
        Habit::Member(x, name) => (
            format!(
                "on(at(P,L,K), {}), call(at(P,L,K), O, _, {})",
                q(x),
                q(name)
            ),
            "O",
        ),
        Habit::Import(x) => (format!("imports_package(M, {}, at(P,L,K))", q(x)), "M"),
        // With `**` nobody can say what is passed.
        Habit::Without(x, a) => (
            format!(
                "target(at(P,L,K), {}), {call},\n    not arg(at(P,L,K), {}, _), not arg(at(P,L,K), \"**\", _)",
                q(x),
                q(a)
            ),
            "O",
        ),
    }
}

/// The rule itself, which needs no other file.
pub(super) fn text(s: &Suggestion) -> String {
    let id = q(&s.id);
    let severity = if s.is_error() { "error" } else { "warn" };
    let mut out = format!("rule({id}, {severity}).\n");
    for (part, says) in [("title", title(s)), ("why", why(s)), ("fix", fix(s))] {
        let _ = writeln!(out, "{part}({id}, {}).", q(&says));
    }
    for glob in globs(&s.lang) {
        let _ = writeln!(out, "applies({id}, {}).", q(glob));
    }
    let (body, subject) = finds(s);
    let own = format!("module(M, P, {}), file(P, code, _)", s.lang);
    let _ = writeln!(out, "\nscope({id}, M) :- {own}.");
    let _ = write!(
        out,
        "violation({id}, {subject}, at(P,L,K)) :-\n    {body},\n    {own}"
    );
    for m in &s.only_in {
        let _ = write!(out, ", not within(M, {})", q(m));
    }
    out + ".\n"
}

/// Text from a commit, on one line.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// The file for a rule: what speaks for it, and the rule.
pub(super) fn file(s: &Suggestion, commits: &[Commit]) -> String {
    let mut out = String::from("% Learned from corrections by `grasp learn --history`:\n");
    let by = s.commits();
    for c in by.iter().take(SHOWN).map(|&i| (i, &commits[i])) {
        let n = s.places.iter().filter(|p| p.commit == c.0).count();
        let (places, title) = (count(n, "place"), plain(&c.1.title));
        let _ = writeln!(out, "%   {}  {places}  {title}", c.1.short);
    }
    if by.len() > SHOWN {
        let _ = writeln!(out, "%   and {}", count(by.len() - SHOWN, "more commit"));
    }
    out + &text(s)
}

/// What it is about, as rules name it.
pub(super) fn named(h: &Habit) -> &str {
    match h {
        Habit::Call(x) | Habit::Member(x, _) | Habit::Import(x) | Habit::Without(x, _) => x,
    }
}
