//! What a new rule is to be, as options or answers say it, and what follows from that.

use super::render::{Named, exact};
use crate::style::{language, listed};
use std::collections::BTreeMap;

/// A kind of rule that can be written from a few answers.
pub struct Template {
    pub name: &'static str,
    pub about: &'static str,
    /// The options it cannot do without, and those it can.
    must: &'static [&'static str],
    may: &'static [&'static str],
}

pub const TEMPLATES: [Template; 4] = [
    Template {
        name: "restricted-call",
        about: "functions that only some modules may call, or none",
        must: &["--target"],
        may: &["--allow", "--within"],
    },
    Template {
        name: "restricted-import",
        about: "packages or modules that only some modules may import, or none",
        must: &["--target"],
        may: &["--allow", "--within"],
    },
    Template {
        name: "naming",
        about: "the word that names of one kind end in",
        must: &["--kind", "--ends-with"],
        may: &["--inherits", "--within", "--allow"],
    },
    Template {
        name: "required-decorator",
        about: "a decorator or attribute that definitions of one kind carry",
        must: &["--kind", "--target"],
        may: &["--inherits", "--within", "--allow"],
    },
];

/// What every template takes. The rest of a rule has defaults, but only its author knows why.
const SHARED: [&str; 8] = [
    "--template",
    "--lang",
    "--id",
    "--why",
    "--title",
    "--fix",
    "--severity",
    "--applies",
];
/// Options that can be given several times.
const MANY: [&str; 5] = [
    "--target",
    "--allow",
    "--within",
    "--ends-with",
    "--applies",
];

/// What was said, by option.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    said: BTreeMap<String, Vec<String>>,
    pub dry_run: bool,
}

fn one_of(what: &str, value: &str, all: &[&str]) -> Result<String, String> {
    let known = all.contains(&value).then(|| value.to_string());
    known.ok_or_else(|| {
        let all = listed(&all.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        format!("{what} takes one of {all}, not `{value}`")
    })
}

/// The kinds of definition that rules can be about in a language.
pub fn kinds(lang: &str) -> &'static [&'static str] {
    match lang {
        "rust" => &["function", "method", "struct", "enum", "interface"],
        "go" => &["function", "method", "struct", "interface"],
        "bash" => &["function"],
        _ => &["class", "function", "method"],
    }
}

/// `value` as this option takes it, or what is wrong with it.
fn valid(flag: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err(format!("{flag} takes one line of text"));
    }
    match flag {
        "--template" => one_of(flag, value, &TEMPLATES.map(|t| t.name)),
        "--lang" => one_of(flag, value, &crate::facts::LANGUAGES),
        "--severity" => one_of(flag, value, &["error", "warn"]),
        "--id" => {
            let rest = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            let good = value.starts_with(|c: char| c.is_ascii_lowercase());
            match good && value.chars().all(rest) {
                true => Ok(value.into()),
                false => Err(format!(
                    "{flag} takes lower-case words joined by -, not `{value}`"
                )),
            }
        }
        "--ends-with" => match value.chars().all(|c| c.is_ascii_alphabetic())
            && !value[1..].contains(|c: char| c.is_ascii_uppercase())
        {
            true => Ok(value.to_ascii_lowercase()),
            false => Err(format!("{flag} takes one word, not `{value}`")),
        },
        "--target" | "--allow" | "--within" | "--inherits" => {
            match value.contains(|c: char| c.is_whitespace() || "\"'(),;".contains(c)) {
                true => Err(format!("{flag} takes a name, not `{value}`")),
                false => Ok(value.replace("::", ".")),
            }
        }
        _ => Ok(value.into()),
    }
}

impl Draft {
    /// Whether `flag` says something about a new rule.
    pub fn takes(flag: &str) -> bool {
        SHARED.contains(&flag) || MANY.contains(&flag) || ["--kind", "--inherits"].contains(&flag)
    }

    pub fn set(&mut self, flag: &str, value: &str) -> Result<(), String> {
        let value = valid(flag, value)?;
        let said = self.said.entry(flag.into()).or_default();
        if !MANY.contains(&flag) {
            said.clear();
        }
        if !said.contains(&value) {
            said.push(value);
        }
        Ok(())
    }

    pub fn all(&self, flag: &str) -> &[String] {
        self.said.get(flag).map_or(&[], Vec::as_slice)
    }

    /// What was said, or nothing.
    pub fn one(&self, flag: &str) -> &str {
        self.all(flag).first().map_or("", String::as_str)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.said.contains_key(flag)
    }

    pub fn template(&self) -> Option<&'static Template> {
        TEMPLATES.iter().find(|t| t.name == self.one("--template"))
    }

    /// The names in the rule that are its own, so that no other rule's can be in their way.
    pub fn prefix(&self) -> String {
        self.one("--id").replace('-', "_")
    }

    /// The options that this rule's template takes, those it needs first.
    pub fn questions(&self) -> impl Iterator<Item = (&'static str, bool)> {
        let of = self.template();
        let must = of.map_or(&[][..], |t| t.must).iter().map(|f| (*f, true));
        must.chain(of.map_or(&[][..], |t| t.may).iter().map(|f| (*f, false)))
    }

    /// What `flag` is when nobody says it, as far as what was said tells.
    pub fn default_of(&self, flag: &str) -> Vec<String> {
        let one = |s: &str| vec![s.to_string()];
        match flag {
            "--id" => one(&self.default_id()),
            "--title" => one(&self.default_title()),
            "--fix" => one(&self.default_fix()),
            "--severity" => one("error"),
            "--applies" => match self.one("--lang") {
                "python" => one("*.py"),
                "rust" => one("*.rs"),
                "go" => one("*.go"),
                "bash" => ["*.sh", "*.bash"].map(String::from).into(),
                _ => ["*.ts", "*.tsx", "*.js", "*.jsx"].map(String::from).into(),
            },
            _ => vec![],
        }
    }

    fn default_id(&self) -> String {
        let (start, name) = match self.one("--template") {
            "restricted-call" => ("calls", self.one("--target")),
            "restricted-import" => ("imports", self.one("--target")),
            "naming" => ("names", self.one("--ends-with")),
            _ => ("needs", self.one("--target")),
        };
        let mut out = String::from(start);
        for word in name.split(|c: char| !c.is_ascii_alphanumeric()) {
            if !word.is_empty() {
                out.push('-');
                out.push_str(&word.to_ascii_lowercase());
            }
        }
        out
    }

    fn default_title(&self) -> String {
        let place = |flag: &str| listed(self.all(flag));
        let area = match self.has("--within") {
            true => format!(" in {}", place("--within")),
            false => String::new(),
        };
        let targets = place("--target");
        let is = match self.all("--target") {
            [_] => "is",
            _ => "are",
        };
        let subject = match self.has("--inherits") {
            true => format!("What inherits {}{area}", self.one("--inherits")),
            false => format!("Every {}{area}", self.one("--kind")),
        };
        let done = match self.one("--template") {
            "restricted-call" => "called",
            "restricted-import" => "imported",
            "naming" => {
                let words = self.all("--ends-with").join(" or ");
                return format!("{subject} has a name that ends in {words}");
            }
            _ => return format!("{subject} carries {}", self.all("--target").join(" or ")),
        };
        match self.has("--allow") {
            true => format!("{targets} {is} {done} only from {}{area}", place("--allow")),
            false => format!("{targets} {is} not {done}{area}"),
        }
    }

    fn default_fix(&self) -> String {
        let through = self.all("--allow").join(" or ");
        match self.one("--template") {
            "naming" => {
                let words = self.all("--ends-with").join(" or ");
                format!("Rename it, with {words} as the last word.")
            }
            "required-decorator" => format!("Add {}.", self.all("--target").join(" or ")),
            _ if self.has("--allow") => {
                format!("Go through {through}, and add there what is missing.")
            }
            "restricted-call" => "Remove the call.".into(),
            _ => "Remove the import.".into(),
        }
    }

    /// Fill in what has a default, and check that the rest fits together. `langs` are the
    /// languages of the codebase.
    pub fn settle(&mut self, langs: &[&str]) -> Result<(), String> {
        if !self.has("--lang")
            && let [lang] = langs
        {
            self.set("--lang", lang)?;
        }
        let shared = ["--template", "--lang", "--why"].map(|f| (f, true));
        let missing: Vec<String> = shared
            .into_iter()
            .chain(self.questions())
            .filter(|(flag, must)| *must && !self.has(flag))
            .map(|(flag, _)| flag.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!("a new rule needs {}", listed(&missing)));
        }
        self.fits()?;
        if self.needs_area() && !self.has("--within") {
            return Err("say which definitions: --within MODULE or --inherits NAME".into());
        }
        self.settle_names()?;
        for flag in SHARED {
            if !self.has(flag) {
                self.said.insert(flag.into(), self.default_of(flag));
            }
        }
        // Defaults are made of names, which can hold what an id cannot.
        valid("--id", self.one("--id")).map(drop)
    }

    /// Whether the template goes with the options there are, and with the language.
    pub fn fits(&self) -> Result<(), String> {
        let used: Vec<&str> = self.questions().map(|(flag, _)| flag).collect();
        for flag in self.said.keys() {
            if !SHARED.contains(&flag.as_str()) && !used.contains(&flag.as_str()) {
                return Err(format!("{} does not use {flag}", self.one("--template")));
            }
        }
        let lang = self.one("--lang");
        match self.one("--template") == "required-decorator" && !["python", "rust"].contains(&lang)
        {
            true => Err(format!("grasp sees no decorators in {}", language(lang))),
            false => Ok(()),
        }
    }

    /// Whether the rule would be about every definition of a kind there is, but for `--within`.
    pub fn needs_area(&self) -> bool {
        self.questions().any(|(flag, _)| flag == "--kind") && !self.has("--inherits")
    }

    /// Check what was said so far against what the language has, and complete the names.
    pub fn settle_names(&mut self) -> Result<(), String> {
        let lang = self.one("--lang").to_string();
        if self.has("--kind") {
            one_of("--kind", self.one("--kind"), kinds(&lang))?;
        }
        if lang == "go" && self.has("--inherits") {
            return Err("nothing in Go says what it inherits".into());
        }
        let of_types = ["class", "struct", "enum"].contains(&self.one("--kind"));
        if self.has("--inherits") && !of_types {
            return Err("--inherits goes with --kind class, struct or enum".into());
        }
        let target = match self.one("--template") {
            "required-decorator" => Some(Named::Decorator),
            "restricted-call" => Some(Named::Function),
            // A package is all there is to its name.
            _ => None,
        };
        for name in self.said.get_mut("--target").into_iter().flatten() {
            // Facts have the modules of Node.js by one name.
            if let Some(rest) = name.strip_prefix("node:").filter(|_| lang == "typescript") {
                *name = rest.into();
            }
        }
        for (flag, what) in [("--target", target), ("--inherits", Some(Named::Base))] {
            for name in self.said.get_mut(flag).into_iter().flatten() {
                if let Some(what) = what {
                    *name = exact(&lang, name, what)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(said: &[(&str, &str)]) -> Draft {
        let mut d = Draft::default();
        for (flag, value) in said {
            d.set(flag, value).expect("a valid option");
        }
        d
    }

    #[test]
    fn what_was_not_said_follows_from_what_was() {
        let mut d = draft(&[
            ("--template", "restricted-call"),
            ("--target", "std::process::Command::new"),
            ("--allow", "app.shell"),
            ("--why", "One place to secure."),
        ]);
        d.settle(&["rust"]).expect("nothing is missing");
        assert_eq!(d.one("--id"), "calls-std-process-command-new");
        assert_eq!(
            d.one("--title"),
            "std.process.Command.new is called only from app.shell"
        );
        assert_eq!((d.one("--applies"), d.one("--severity")), ("*.rs", "error"));
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let settled = |said: &[(&str, &str)], langs: &[&str]| {
            draft(said).settle(langs).expect_err("it does not fit")
        };
        let missing = settled(&[("--template", "naming")], &["go", "rust"]);
        assert_eq!(
            missing,
            "a new rule needs --lang, --why, --kind and --ends-with"
        );
        let call = [
            ("--template", "restricted-call"),
            ("--why", "w"),
            ("--target", "a.b"),
        ];
        let unused = settled(&[&call[..], &[("--kind", "class")]].concat(), &["python"]);
        assert_eq!(unused, "restricted-call does not use --kind");
        let mut d = Draft::default();
        for (flag, value) in [
            ("--id", "No_Shell"),
            ("--ends-with", "BaseRepository"),
            ("--target", "a b"),
            ("--template", "magic"),
            ("--why", "two\nlines"),
        ] {
            assert!(d.set(flag, value).is_err(), "{flag} {value}");
        }
    }
}
