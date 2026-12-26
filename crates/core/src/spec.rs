//! `grasp spec`, what an agent reads instead of a skill file, and `grasp test`, every rule
//! against its own good and bad examples.

use crate::check::{Meta, Outcome, Session};
use crate::cli::{Failure, load, outcome, rules_dir};
use crate::glob::glob;
use crate::language::{known_as, language};
use crate::options::Args;
use crate::rules::RuleSet;
use crate::source::{self, Files};
use crate::style::{Style, count};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const EXCERPT_LINES: usize = 14;

/// Source of the definition at `line`, decorators included, and the language it is in.
fn excerpt(root: &Path, files: &Files, path: &str, line: i64) -> (Vec<String>, &'static str) {
    let owned;
    let src: &[u8] = if let Some(s) = files.get(path) {
        s
    } else if let Ok(b) = std::fs::read(root.join(path)) {
        owned = b;
        &owned
    } else {
        return Default::default();
    };
    let lang = language(path, src).unwrap_or_default();
    let Some((start, end)) = usize::try_from(line).ok().and_then(|l| match lang {
        "rust" => grasp_rust::definition(src, l),
        "go" => grasp_go::definition(src, l),
        "typescript" => grasp_typescript::definition(src, path, l),
        "bash" => grasp_bash::definition(src, l),
        _ => grasp_python::definition(src, l),
    }) else {
        return (vec![], lang);
    };
    let text = String::from_utf8_lossy(src);
    let lines = text.lines().skip(start - 1).take(end + 1 - start);
    (lines.map(str::to_string).collect(), lang)
}

/// How many leading directories two paths share.
fn shared(a: &str, b: &str) -> usize {
    a.split('/')
        .zip(b.split('/'))
        .take_while(|(x, y)| x == y)
        .count()
}

/// Compliant code from this repo, so the example is never stale: prefer one that fits, then the
/// nearest to the file being edited, then the shortest.
fn example(
    root: &Path,
    files: &Files,
    locations: &HashMap<String, (String, i64)>,
    found: &[String],
    here: &str,
) -> (String, i64) {
    let mut near: Vec<&String> = found.iter().collect();
    near.sort_by_key(|s| std::cmp::Reverse(shared(&locations[*s].0, here)));
    near.truncate(40);
    let rank = |s: &String| {
        let (p, line) = &locations[s];
        let n = excerpt(root, files, p, *line).0.len();
        (
            n > EXCERPT_LINES,
            std::cmp::Reverse(shared(p, here)),
            n,
            s.clone(),
        )
    };
    let best = near
        .into_iter()
        .min_by_key(|s| rank(s))
        .expect("found is not empty");
    locations[best].clone()
}

/// What a rule or piece of advice asks for.
fn entry(out: &mut dyn Write, s: Style, id: &str, m: &Meta, kind: &str) -> Result<(), Failure> {
    let kind = s.severity(kind);
    writeln!(out, "## {} ({kind})\n{}", s.bold(id), m.title)?;
    writeln!(
        out,
        "{} {}\n{} {}",
        s.dim("Why:"),
        m.why,
        s.dim("Do:"),
        m.fix
    )?;
    Ok(())
}

/// The names of the file that is asked about, when one is.
fn asked(a: &Args) -> Option<Vec<String>> {
    let path = a.path.as_ref()?;
    Some(known_as(path, &source::head(&a.root.join(path))))
}

/// Whether a rule's `applies` means a file of one of these names.
fn means(pattern: &str, names: &Option<Vec<String>>) -> bool {
    names.iter().flatten().any(|n| glob(pattern, n))
}

/// Keep the most local information first. A budget drops whole entries only.
fn compact(a: &Args, res: &Outcome, out: &mut dyn Write) -> Result<(), Failure> {
    let path = a.path.as_deref();
    let names = asked(a);
    let here = |id: &str| {
        res.violations
            .iter()
            .chain(&res.unknowns)
            .any(|f| f.rule == id && Some(f.path.as_str()) == path)
    };
    let testing = path.is_some_and(|p| p.contains("test") || p.contains(".spec."));
    let mut rows = vec![];
    for (entries, advice) in [(&res.meta, false), (&res.advice, true)] {
        for (id, m) in entries {
            let applies = |g: &&String| names.is_none() || means(g, &names);
            let Some(specific) = m.applies.iter().filter(applies).map(|g| g != "*").max() else {
                if path.is_some() {
                    continue;
                }
                rows.push(((true, true, true, true, advice, id), m));
                continue;
            };
            let local = matches!(
                id.as_str(),
                "gateways" | "layers" | "class-names" | "env-access" | "processes" | "prints"
            );
            let priority = (
                !here(id),
                !(specific || local),
                !(testing && id.contains("test")),
                m.severity != "error",
                advice,
                id,
            );
            rows.push((priority, m));
        }
    }
    rows.sort_by_key(|(priority, _)| *priority);
    let mut left = a.budget.unwrap_or(usize::MAX);
    let mut skipped = 0;
    for ((_, _, _, _, advice, id), m) in rows {
        let kind = if advice { "advice" } else { &m.severity };
        let row = format!(
            "[{kind}] {id} — {}. {}",
            m.title.trim_end_matches('.'),
            m.fix
        );
        let size = row.split_whitespace().count();
        if size <= left {
            writeln!(out, "{row}")?;
            left -= size;
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 && left > 0 {
        match left {
            1 => writeln!(out, "…")?,
            2 => writeln!(out, "{skipped} omitted")?,
            _ => writeln!(out, "{skipped} entries omitted")?,
        }
    }
    Ok(())
}

pub fn spec(a: &Args, out: &mut dyn Write, session: Option<&mut Session>) -> Result<i32, Failure> {
    let brief = a.compact || a.budget.is_some();
    let examples = !brief && !a.no_examples;
    let (res, files) = match session {
        Some(s) => {
            let res = s.check(examples).map_err(Failure::Other)?;
            (
                res,
                if examples {
                    s.files().clone()
                } else {
                    Files::new()
                },
            )
        }
        None => {
            // Examples are read from the tree, the few that are shown.
            (outcome(a, None, examples)?.0, Files::new())
        }
    };
    if brief {
        return compact(a, &res, out).map(|_| 0);
    }
    let style = Style::of(a);
    let names = asked(a);
    let applies = |m: &Meta| names.is_none() || m.applies.iter().any(|g| means(g, &names));
    let here = a.path.as_deref().unwrap_or("");
    let here = here.rsplit_once('/').map_or(here, |(d, _)| d);
    for (rid, m) in &res.meta {
        if !applies(m) {
            continue;
        }
        entry(out, style, rid, m, &m.severity)?;
        let found: Vec<String> = res
            .exemplars
            .get(rid)
            .map(|xs| {
                xs.iter()
                    .filter(|s| res.locations.contains_key(*s))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !found.is_empty() && !a.no_examples {
            let (p, line) = example(&a.root, &files, &res.locations, &found, here);
            let (code, lang) = excerpt(&a.root, &files, &p, line);
            let place = style.place(&format!("{p}:{line}"));
            writeln!(out, "{} {place}:\n```{lang}", style.dim("Like"))?;
            for l in code.iter().take(EXCERPT_LINES) {
                writeln!(out, "{l}")?;
            }
            if code.len() > EXCERPT_LINES {
                writeln!(out, "    ...")?;
            }
            writeln!(out, "```")?;
        }
        writeln!(out)?;
    }
    let advice: Vec<&(String, Meta)> = res.advice.iter().filter(|(_, m)| applies(m)).collect();
    if !advice.is_empty() {
        writeln!(out, "### {}\n", style.bold("Not checked by grasp"))?;
        for (id, m) in advice {
            entry(out, style, id, m, "advice")?;
            writeln!(out)?;
        }
    }
    Ok(0)
}

fn dirs(p: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

fn test_ids<'r>(a: &Args, rules: &'r RuleSet) -> Result<Vec<&'r str>, Failure> {
    let ids: Vec<_> = rules
        .parsed
        .iter()
        .filter_map(crate::rules::rule_id)
        .filter(|id| a.test_rule.as_deref().is_none_or(|wanted| wanted == *id))
        .collect();
    if let Some(id) = &a.test_rule
        && ids.is_empty()
    {
        return Err(Failure::Usage(format!("no active rule named {id}")));
    }
    Ok(ids)
}

/// Every rule must flag its bad fixtures and pass its good ones.
pub fn test(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    let rules = load(&dir)?;
    let ids = test_ids(a, &rules)?;
    let root = dir.join("fixtures");
    let common = if root.join("_common").is_dir() {
        source::from_dir(&root.join("_common"), &[])
    } else {
        Files::new()
    };
    let style = Style::of(a);
    let (mut failed, mut cases, mut seen) = (0, 0, HashMap::<String, Vec<String>>::new());
    for rule_dir in dirs(&root)
        .into_iter()
        .filter(|d| d.file_name().is_some_and(|n| n != "_common"))
    {
        let Some(rid) = rule_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
        else {
            continue;
        };
        if rules.off.contains(&rid) || a.test_rule.as_ref().is_some_and(|wanted| *wanted != rid) {
            continue;
        }
        for case in dirs(&rule_dir) {
            let Some(name) = case.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            let want = name.split('-').next().unwrap_or("").to_string();
            let got = fixture(&rules, &common, &rid, &case)?;
            let ok = got == want;
            failed += usize::from(!ok);
            seen.entry(rid.clone()).or_default().push(want.clone());
            cases += 1;
            if !ok {
                let label = style.bad("failed");
                writeln!(out, "{label} {rid}/{name}: expected {want}, got {got}")?;
            } else if a.verbose {
                writeln!(out, "{} {rid}/{name}", style.good("ok"))?;
            }
        }
    }
    for rid in ids {
        for need in ["bad", "good"] {
            if !seen.get(rid).is_some_and(|w| w.iter().any(|x| x == need)) {
                failed += 1;
                writeln!(out, "{} {rid}: has no {need} example", style.bad("failed"))?;
            }
        }
    }
    let verdict = match failed {
        0 => format!("{}:", style.good("Passed")),
        n => format!("{}: {} in", style.bad("Failed"), count(n, "problem")),
    };
    let (cases, rules) = (count(cases, "example"), count(seen.len(), "rule"));
    writeln!(out, "{verdict} {cases} for {rules}")?;
    Ok(i32::from(failed > 0))
}

/// What rule `rid` makes of one example: "bad", "unknown" or "good". An example is a directory
/// of files, or `head/` and `base/` for rules about change; `common` files are added to both.
fn fixture(
    rules: &RuleSet,
    common: &Files,
    rid: &str,
    case: &Path,
) -> Result<&'static str, Failure> {
    let two = case.join("head").is_dir();
    let own_head: Files = source::from_dir(&if two { case.join("head") } else { case.into() }, &[])
        .into_iter()
        .filter(|(p, _)| p != "facts.jsonl")
        .collect();
    let own_base = if two {
        source::from_dir(&case.join("base"), &[])
    } else {
        Files::new()
    };
    let mut head = common.clone();
    head.extend(own_head.clone());
    let base = two.then(|| {
        let mut b = common.clone();
        b.extend(own_base.clone());
        b
    });
    let mut s = Session::with_files(rules.clone(), case, base).map_err(Failure::Other)?;
    let ext = case.join("facts.jsonl");
    if ext.is_file() {
        s.set_external(&[ext], &[]).map_err(Failure::Other)?;
    }
    let res = s.check_files(head, false).map_err(Failure::Other)?;
    if !res.parse_errors.is_empty() {
        return Ok("one that does not parse"); // whatever it is named, it shows nothing
    }
    // findings in the shared stubs do not count
    let mine = |p: &str| own_head.contains_key(p) || own_base.contains_key(p);
    let bad = res
        .violations
        .iter()
        .any(|f| f.rule == rid && mine(&f.path));
    let unk = res.unknowns.iter().any(|f| f.rule == rid && mine(&f.path));
    Ok(if bad {
        "bad"
    } else if unk {
        "unknown"
    } else {
        "good"
    })
}
