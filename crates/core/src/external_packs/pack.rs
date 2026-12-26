//! A pack's files, and all that has to hold of them before any is installed: plain paths, valid
//! rules that touch nothing but their own, and examples that show what each rule finds.

use super::fetch::Scratch;
use super::manifest::{self, Manifest, Version, is_hidden};
use crate::guard::hex;
use crate::options::Args;
use crate::program::Program;
use crate::rules::{INTERFACE, validate};
use crate::source::{Files, wanted};
use grasp_engine::syntax::{Ast, Rule};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The most a pack can hold: enough for any set of rules, too little to fill a disk.
const FILES: usize = 1000;
const FILE_BYTES: u64 = 256 * 1024;
const ALL_BYTES: u64 = 4 * 1024 * 1024;
const PATH: usize = 200;
/// The deepest brackets and the most arithmetic of one statement. Reading a rule takes stack for
/// each, and running out of it would end grasp without a word.
const NESTED: usize = 50;
const OPERATORS: usize = 200;

/// The files of a pack, as they are read.
#[derive(Default)]
pub struct Intake {
    pub files: Files,
    bytes: u64,
    /// Without capitals: some file systems do not tell them apart.
    seen: BTreeSet<String>,
}

impl Intake {
    /// Whether the file at `path` is part of a pack. Others in the same place are left alone.
    pub fn wants(path: &str) -> bool {
        let named = |n: &str| path == n || path.starts_with(&format!("{n}."));
        path.starts_with("fixtures/")
            || !path.contains('/')
                && (path == manifest::FILE
                    || path.ends_with(".lp")
                    || ["README", "LICENSE", "NOTICE"].iter().any(|n| named(n)))
    }

    /// Whether there can be such files in the directory `path`.
    pub fn enters(path: &str) -> bool {
        path == "fixtures" || path.starts_with("fixtures/")
    }

    /// Whether one more file can be read.
    pub fn admit(&mut self, path: &str, plain: bool, size: u64) -> Result<(), String> {
        check_path(path)?;
        if !plain {
            return Err(format!("{path} is a link or no plain file"));
        }
        if !self.seen.insert(path.to_lowercase()) {
            return Err(format!("{path} is there twice, but for capitals"));
        }
        self.bytes += size;
        if size > FILE_BYTES || self.bytes > ALL_BYTES || self.seen.len() > FILES {
            return Err(format!(
                "{path} is too much: a pack has up to {FILES} files of {} KiB each and {} MiB together",
                FILE_BYTES / 1024,
                ALL_BYTES / 1024 / 1024
            ));
        }
        Ok(())
    }
}

/// A path that stays where it is put, on any file system.
pub fn check_path(path: &str) -> Result<(), String> {
    let part = |p: &str| {
        let odd = |c: char| is_hidden(c) || matches!(c, '\\' | ':' | '\n' | '\t' | '\u{fffd}');
        !p.is_empty() && !p.starts_with('.') && !p.ends_with([' ', '.']) && !p.contains(odd)
    };
    if path.len() > PATH || !path.split('/').all(part) {
        return Err(format!(
            "`{}` is no path for a pack's file",
            path.escape_debug()
        ));
    }
    Ok(())
}

/// Whether a rule file can be read at all: no statement goes too deep.
fn check_depth(text: &str) -> Result<(), String> {
    let (mut depth, mut operators) = (0usize, 0);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skipped = if let Some(comment) = rest.strip_prefix("%*") {
            comment.find("*%").map_or(rest.len(), |n| n + 4)
        } else if c == '%' {
            rest.find('\n').unwrap_or(rest.len())
        } else if c == '"' {
            let mut escaped = false;
            let end = rest[1..].find(|c| {
                let ends = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                ends
            });
            end.map_or(rest.len(), |n| n + 2)
        } else {
            match c {
                '(' | '{' => depth += 1,
                ')' | '}' => depth = depth.saturating_sub(1),
                '+' | '-' | '*' | '/' | '\\' => operators += 1,
                '.' => (depth, operators) = (0, 0),
                _ => {}
            }
            c.len_utf8()
        };
        if depth > NESTED || operators > OPERATORS {
            let line = text[..text.len() - rest.len()].matches('\n').count() + 1;
            return Err(format!("line {line}: this statement goes too deep"));
        }
        rest = &rest[skipped..];
    }
    Ok(())
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// What a rule file gives names to.
#[derive(Default)]
pub struct Names {
    /// Rules and advice.
    pub ids: BTreeSet<String>,
    /// Predicates that are not grasp's.
    pub helpers: BTreeSet<(String, usize)>,
}

impl Names {
    pub fn of(rules: &[Rule]) -> Names {
        let mut out = Names::default();
        for r in rules {
            let (name, args) = (r.head.name.as_str(), &r.head.args);
            match args.first() {
                Some(Ast::Str(id)) if matches!(name, "rule" | "advice") => {
                    out.ids.insert(id.clone());
                }
                _ if !is_interface(name) => {
                    out.helpers.insert((name.into(), args.len()));
                }
                _ => {}
            }
        }
        out
    }
}

fn is_interface(name: &str) -> bool {
    INTERFACE.iter().any(|(p, _)| *p == name)
}

pub struct Pack {
    pub manifest: Manifest,
    /// By their path in the pack.
    pub files: Files,
    pub names: Names,
    /// Predicates whose facts come from other tools.
    pub external: BTreeMap<String, usize>,
}

/// Every statement is about the pack's own rules, and what it derives is named after the pack,
/// so that installing it cannot change what other rules find.
fn check_reach(manifest: &Manifest, names: &Names, rules: &[Rule]) -> Result<(), String> {
    let (rule, helper) = (
        format!("{}-", manifest.name),
        format!("{}_", manifest.name.replace('-', "_")),
    );
    if names.ids.is_empty() {
        return Err("it has no rule".into());
    }
    if let Some(id) = names.ids.iter().find(|id| !id.starts_with(&rule)) {
        return Err(format!(
            "rule {id}: its name has to start with `{rule}`, as all in this pack"
        ));
    }
    if let Some((name, _)) = names.helpers.iter().find(|(n, _)| !n.starts_with(&helper)) {
        return Err(format!(
            "`{name}` has to start with `{helper}`, as every predicate that this pack defines"
        ));
    }
    for r in rules {
        let name = r.head.name.as_str();
        let own = |t: &Ast| matches!(t, Ast::Str(id) if names.ids.contains(id));
        if matches!(name, "exclude" | "off") {
            return Err(format!(
                "`{name}` is for the project to say, not for a pack"
            ));
        }
        if name == "rule" && !r.body.is_empty() {
            return Err("`rule` takes no conditions".into());
        }
        if is_interface(name) && name != "external" && !r.head.args.first().is_some_and(own) {
            return Err(format!(
                "line {}: `{name}` has to name one of the pack's own rules",
                r.line
            ));
        }
    }
    Ok(())
}

impl Pack {
    pub fn read(files: Files, grasp: Version) -> Result<Pack, String> {
        let text = |path: &str, bytes: &[u8]| {
            let text = String::from_utf8(bytes.to_vec());
            text.map_err(|_| format!("{path} is not UTF-8"))
        };
        let file = files.get(manifest::FILE);
        let file = file.ok_or_else(|| format!("there is no {} there", manifest::FILE))?;
        let manifest = Manifest::read(&text(manifest::FILE, file)?, grasp)
            .map_err(|e| format!("{}: {e}", manifest::FILE))?;
        let mut sources = vec![];
        for (path, bytes) in files.iter().filter(|(p, _)| !p.contains('/')) {
            if path == "baseline.lp" {
                return Err("a baseline is for the project to accept, not for a pack".into());
            }
            if path.ends_with(".lp") {
                let text = text(path, bytes)?;
                if text.chars().any(is_hidden) {
                    return Err(format!("{path} has hidden characters"));
                }
                check_depth(&text).map_err(|e| format!("{path}: {e}"))?;
                sources.push((path.clone(), text));
            }
        }
        let rules = validate(sources)?;
        // Before those that are turned off are gone.
        if !rules.off.is_empty() {
            return Err("`off` is for the project to say, not for a pack".into());
        }
        let names = Names::of(&rules.parsed);
        check_reach(&manifest, &names, &rules.parsed)?;
        let pack = Pack {
            manifest,
            files,
            names,
            external: rules.external,
        };
        let checked = rules
            .parsed
            .iter()
            .filter_map(crate::rules::rule_id)
            .collect();
        pack.check_fixtures(&checked)?;
        Ok(pack)
    }

    /// Every rule has a good and a bad example, and every example has code that can be read.
    fn check_fixtures(&self, rules: &BTreeSet<&str>) -> Result<(), String> {
        // Whether an example has code, by rule and name.
        let mut cases: BTreeMap<(&str, &str), bool> = BTreeMap::new();
        let mut code = vec![];
        for (path, bytes) in self.files.iter().filter(|(p, _)| p.contains('/')) {
            let parts: Vec<&str> = path.splitn(4, '/').collect();
            let [_, rule, case, inside] = parts[..] else {
                return Err(format!("{path} is not in fixtures/RULE/EXAMPLE/"));
            };
            if !rules.contains(rule) {
                return Err(format!("{path}: this pack has no rule `{rule}`"));
            }
            if !["good-", "bad-", "unknown-"]
                .iter()
                .any(|k| case.starts_with(k))
            {
                return Err(format!(
                    "{path}: an example is called good-, bad- or unknown-something"
                ));
            }
            let is_code =
                wanted(inside, &[], || bytes.clone()) && !crate::program::is_manifest(inside);
            *cases.entry((rule, case)).or_default() |= is_code;
            if is_code {
                code.push((path.clone(), bytes.clone()));
            }
        }
        for rule in rules {
            for kind in ["good-", "bad-"] {
                let mut of_rule = cases.keys().filter(|(r, _)| r == rule);
                if !of_rule.any(|(_, case)| case.starts_with(kind)) {
                    return Err(format!("{rule} has no {kind}example in fixtures/{rule}/"));
                }
            }
        }
        if let Some(((rule, case), _)) = cases.iter().find(|(_, code)| !**code) {
            return Err(format!("fixtures/{rule}/{case} has no code in it"));
        }
        let read = Program::default().irs(code);
        let broken = read
            .iter()
            .find_map(|ir| Some((&ir.path, ir.error.as_ref()?)));
        broken.map_or(Ok(()), |(path, e)| Err(format!("{path}: {e}")))
    }

    /// Run the rules over their examples, as `grasp test` does.
    pub fn test(&self, scratch: &Scratch) -> Result<(), String> {
        for (path, bytes) in &self.files {
            let to = scratch.0.join(path);
            let parent = to.parent().unwrap_or(&scratch.0);
            let written = std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&to, bytes));
            written.map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        }
        let a = Args {
            rules: Some(scratch.0.clone()),
            ..Args::default()
        };
        let mut said = vec![];
        match crate::spec::test(&a, &mut said) {
            Ok(0) => Ok(()),
            Ok(_) => Err(format!(
                "its examples do not hold\n{}",
                String::from_utf8_lossy(&said).trim_end()
            )),
            Err(crate::cli::Failure::Rules(e) | crate::cli::Failure::Other(e)) => Err(e),
            Err(_) => Err("its examples cannot be checked".into()),
        }
    }

    /// The one checksum of all its files, whose order and names count too.
    pub fn sha256(&self) -> String {
        let mut h = Sha256::new();
        for (path, bytes) in &self.files {
            for part in [path.as_bytes(), bytes] {
                h.update((part.len() as u64).to_le_bytes());
                h.update(part);
            }
        }
        hex(&h.finalize())
    }

    /// Its files by where they go in the rules directory.
    pub fn installed(&self) -> BTreeMap<String, &[u8]> {
        let place = |path: &str| match path.starts_with("fixtures/") {
            true => path.to_string(),
            false => format!("packs/{}/{path}", self.manifest.name),
        };
        self.files
            .iter()
            .map(|(path, bytes)| (place(path), &bytes[..]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "\
rule(\"p-a\", error).
title(\"p-a\", \"T\"). why(\"p-a\", \"W\"). fix(\"p-a\", \"F\"). applies(\"p-a\", \"*.py\").
scope(\"p-a\", M) :- module(M, _, _).
violation(\"p-a\", S, S) :- p_bad(S).
p_bad(S) :- dynamic(S, eval).
";

    fn read(more: &str, files: &[(&str, &str)]) -> Result<Pack, String> {
        let manifest = r#"{"format": 1, "name": "p", "version": "1.0.0", "summary": "S",
            "license": "MIT", "languages": ["python"], "grasp": ">=0.1.0"}"#;
        let rules = format!("{RULE}{more}\n");
        let mut all = Files::new();
        for (path, text) in [
            (manifest::FILE, manifest),
            ("a.lp", &rules),
            ("fixtures/p-a/bad-x/a.py", "eval(x)\n"),
            ("fixtures/p-a/good-x/a.py", "f(x)\n"),
        ] {
            all.insert(path.into(), text.into());
        }
        for (path, text) in files {
            match text.is_empty() {
                true => all.remove(*path),
                false => all.insert(path.to_string(), text.as_bytes().to_vec()),
            };
        }
        Pack::read(all, Version::of_grasp()?)
    }

    #[test]
    fn a_pack_is_about_its_own_rules_only() {
        assert!(read("", &[]).is_ok());
        for (more, says) in [
            ("exclude(\"src/*\").", "`exclude` is for the project"),
            ("off(\"p-a\").", "`off` is for the project"),
            ("own(S) :- dynamic(S, eval).", "has to start with `p_`"),
            ("violation(\"no-eval\", S, S) :- p_bad(S).", "own rules"),
            (
                "p_id(\"no-eval\"). violation(R, S, S) :- p_bad(S), p_id(R).",
                "",
            ),
            ("title(\"no-eval\", \"T\").", "own rules"),
            ("target(S, S) :- p_bad(S).", "rules may not derive `target`"),
            ("p_x(S) :- own(S).", "nothing defines own/1"),
            ("% \u{202e}", "hidden characters"),
            ("#script(python) p_x. #end.", "a.lp"),
        ] {
            let e = read(more, &[]).map(|p| p.sha256()).expect_err(more);
            assert!(e.contains(says), "{more}: {e}");
        }
    }

    #[test]
    fn a_pack_shows_what_its_rules_find() {
        for (file, text, says) in [
            ("fixtures/p-a/bad-x/a.py", "", "has no bad-example"),
            ("fixtures/p-a/good-x/a.py", "", "has no good-example"),
            ("fixtures/p-a/good-y/a.txt", "x", "good-y has no code"),
            ("fixtures/p-a/good-y/a.py", "def (", "good-y/a.py"),
            ("fixtures/p-b/good-x/a.py", "x", "no rule `p-b`"),
            ("fixtures/_common/x/a.py", "x", "no rule `_common`"),
            ("fixtures/p-a/fine/a.py", "x", "an example is called"),
            ("fixtures/p-a/a.py", "x", "is not in fixtures/RULE/EXAMPLE/"),
            ("baseline.lp", "x", "a baseline is for the project"),
            (manifest::FILE, "", "there is no grasp-pack.json"),
        ] {
            let e = read("", &[(file, text)]).map(|p| p.sha256());
            let e = e.expect_err(file);
            assert!(e.contains(says), "{file}: {e}");
        }
    }

    #[test]
    fn paths_stay_inside() {
        for path in ["a.lp", "fixtures/r/good-x/app/[id]/(g)/page.tsx"] {
            assert!(check_path(path).is_ok(), "{path}");
        }
        for path in [
            "", "/a", "../a", "a/../b", "a//b", "./a", "a/", ".git/a", "a\\b", "c:a", "a\nb", "a.",
        ] {
            assert!(check_path(path).is_err(), "{path}");
        }
        assert!(!Intake::wants("sub/a.lp") && !Intake::wants("setup.py"));
        let mut all = Intake::default();
        assert!(all.admit("a.lp", true, 1).is_ok());
        assert!(all.admit("A.lp", true, 1).is_err());
        assert!(all.admit("b.lp", false, 1).is_err());
        assert!(all.admit("c.lp", true, FILE_BYTES + 1).is_err());
    }

    #[test]
    fn a_statement_cannot_use_up_the_stack() {
        for (open, one, close) in [("(", "1", ")"), ("-", "1", ""), ("1+", "1", "")] {
            let deep = |n| format!("p_x({}{one}{}).", open.repeat(n), close.repeat(n));
            assert!(check_depth(&deep(20).repeat(100)).is_ok(), "{open}");
            let text = format!("% (\n\n{}", deep(100_000));
            let e = check_depth(&text).expect_err(open);
            assert!(e.starts_with("line 3: "), "{e}");
        }
        let quoted = "(-\\\"".repeat(1000);
        for text in [format!("p_x(\"{quoted}\")."), format!("%* {quoted}\n *%")] {
            assert!(check_depth(&text).is_ok());
        }
    }

    #[test]
    fn a_checksum_covers_names_and_content() {
        let one = |path: &str, text: &str| read("", &[(path, text)]).expect("valid").sha256();
        let all = [
            one("README", "ab"),
            one("README.a", "b"),
            one("README", "b"),
        ];
        assert!(all[0] != all[1] && all[1] != all[2] && all[0] != all[2]);
        assert_eq!(one("README", "ab"), all[0]);
    }
}
