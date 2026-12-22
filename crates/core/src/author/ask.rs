//! `grasp rule new` at a terminal: a question for each thing that no option said.

use super::draft::{Draft, TEMPLATES, kinds};
use crate::cli::Failure;
use crate::style::{Style, listed};
use std::io::{BufRead, Write};

pub struct Wizard<'a> {
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    pub style: Style,
}

/// What to ask for an option, by what the rule is about.
fn question(template: &str, flag: &str) -> &'static str {
    match (flag, template) {
        ("--target", "restricted-call") => "Which functions? (such as os.system)",
        ("--target", "restricted-import") => "Which packages or modules? (such as requests)",
        ("--target", _) => "Which decorator or attribute? (such as app.auth.login)",
        ("--allow", "restricted-call" | "restricted-import") => {
            "Which modules may, with what is inside them? (empty: none)"
        }
        ("--allow", _) => "Which modules does it leave out? (empty: none)",
        ("--within", _) => "Which modules is it about? (empty: all)",
        ("--inherits", _) => "Only what inherits from which class or trait? (empty: any)",
        ("--ends-with", _) => "Which word do the names end in? (such as Repository)",
        ("--kind", _) => "Which definitions?",
        ("--why", _) => "Why does this matter? Agents read this and follow it",
        ("--title", _) => "The rule in one sentence",
        ("--fix", _) => "What to do about a finding",
        ("--severity", _) => "error or warn?",
        ("--lang", _) => "Which language?",
        _ => "The rule's id",
    }
}

impl Wizard<'_> {
    /// One line of an answer.
    fn read(&mut self, asked: &str, default: &str) -> Result<String, Failure> {
        let default_shown = match default {
            "" => String::new(),
            _ => format!(" {}", self.style.dim(&format!("[{default}]"))),
        };
        write!(self.out, "{}{default_shown} ", self.style.bold(asked))?;
        self.out.flush()?;
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            writeln!(self.out)?;
            return Err(Failure::Other("stopped: nothing was written".into()));
        }
        Ok(match line.trim() {
            "" => default.into(),
            said => said.into(),
        })
    }

    /// Ask for `flag` until the answer is one.
    fn ask(&mut self, d: &mut Draft, flag: &str, must: bool) -> Result<(), Failure> {
        if d.has(flag) {
            return Ok(());
        }
        let asked = question(d.one("--template"), flag);
        let asked = match asked.split_once(" (empty") {
            Some((asked, _)) if must => asked,
            _ => asked,
        };
        let asked = match flag {
            "--kind" => format!("{asked} ({})", kinds(d.one("--lang")).join(", ")),
            _ => asked.to_string(),
        };
        let default = d.default_of(flag).join(", ");
        loop {
            let said = self.read(&asked, &default)?;
            if said.is_empty() && !must {
                return Ok(());
            }
            // Only names come in lists: a sentence can have a comma in it.
            let list = ["--target", "--allow", "--within", "--ends-with"].contains(&flag);
            let parts: Vec<&str> = match list {
                true => said.split(',').collect(),
                false => vec![&said],
            };
            let mut next = d.clone();
            let set = parts.iter().try_for_each(|x| next.set(flag, x));
            match set.and_then(|()| next.settle_names()) {
                Ok(()) => {
                    *d = next;
                    return Ok(());
                }
                Err(e) => writeln!(self.out, "  {e}")?,
            }
        }
    }

    fn template(&mut self, d: &mut Draft) -> Result<(), Failure> {
        if d.has("--template") {
            return Ok(());
        }
        writeln!(self.out, "{}", self.style.bold("What is the rule about?"))?;
        for (i, t) in TEMPLATES.iter().enumerate() {
            let name = self.style.place(&format!("{:<20}", t.name));
            writeln!(self.out, "  {} {name}{}", i + 1, t.about)?;
        }
        loop {
            let said = self.read("Number or name:", "")?;
            let number = said.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let named = number.and_then(|n| TEMPLATES.get(n));
            match d.set("--template", named.map_or(&said, |t| t.name)) {
                Ok(()) => return Ok(()),
                Err(e) => writeln!(self.out, "  {e}")?,
            }
        }
    }

    /// Ask for what `d` does not say yet. `langs` are the languages of the codebase.
    pub fn fill(&mut self, d: &mut Draft, langs: &[&str]) -> Result<(), Failure> {
        self.template(d)?;
        match langs {
            [lang] if !d.has("--lang") => d.set("--lang", lang).map_err(Failure::Usage)?,
            _ => {
                if !d.has("--lang") {
                    let langs: Vec<String> = langs.iter().map(|l| l.to_string()).collect();
                    writeln!(self.out, "  this codebase has {}", listed(&langs))?;
                }
                self.ask(d, "--lang", true)?;
            }
        }
        // What an option says is not asked for again, so it has to be right.
        d.fits().map_err(Failure::Usage)?;
        d.settle_names().map_err(Failure::Usage)?;
        let own: Vec<_> = d.questions().collect();
        for (flag, must) in own {
            let must = must || flag == "--within" && d.needs_area();
            self.ask(d, flag, must)?;
        }
        for flag in ["--why", "--title", "--fix", "--severity", "--id"] {
            self.ask(d, flag, true)?;
        }
        Ok(())
    }

    /// Show what would be written and ask whether to.
    pub fn agree(&mut self, text: &str) -> Result<bool, Failure> {
        writeln!(self.out, "\n{text}")?;
        let said = self.read("Write it?", "yes")?;
        Ok(["y", "yes"].contains(&said.to_lowercase().as_str()))
    }
}
