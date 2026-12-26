//! Colours for a terminal. Everything reads the same without them: pipes, files and agents get
//! plain text.

use crate::options::Args;

#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    on: bool,
}

impl Style {
    /// As the command line has it; `main` decides when it does not say.
    pub fn of(a: &Args) -> Style {
        Style {
            on: a.color == Some(true),
        }
    }

    fn paint(self, code: &str, text: &str) -> String {
        match self.on && !text.is_empty() {
            true => format!("\x1b[{code}m{text}\x1b[0m"),
            false => text.to_string(),
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }

    /// For what matters less than the text around it.
    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn place(self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn good(self, text: &str) -> String {
        self.paint("1;32", text)
    }

    pub fn bad(self, text: &str) -> String {
        self.paint("1;31", text)
    }

    pub fn caution(self, text: &str) -> String {
        self.paint("1;33", text)
    }

    pub fn unsure(self, text: &str) -> String {
        self.paint("1;35", text)
    }

    /// A severity as people read it, in its colour.
    pub fn severity(self, severity: &str) -> String {
        match severity {
            "error" => self.bad("error"),
            "warn" => self.caution("warning"),
            s => self.bold(s),
        }
    }
}

/// A language as people write it.
pub fn language(name: &str) -> &str {
    match name {
        "python" => "Python",
        "rust" => "Rust",
        "typescript" => "TypeScript",
        "go" => "Go",
        "bash" => "Bash",
        other => other,
    }
}

/// `a`, `a and b`, `a, b and c`.
pub fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `1 rule`, `2 rules`, `1,200 rules`.
pub fn count(n: usize, what: &str) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    match (n, what.strip_suffix("ry")) {
        (1, _) => format!("{out} {what}"),
        (_, Some(stem)) => format!("{out} {stem}ries"),
        _ if what.ends_with("ss") || what.ends_with("ch") => format!("{out} {what}es"),
        _ => format!("{out} {what}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_naturally() {
        let all = [0, 1, 999, 1000, 1_234_567].map(|n| count(n, "rule"));
        assert_eq!(
            all,
            [
                "0 rules",
                "1 rule",
                "999 rules",
                "1,000 rules",
                "1,234,567 rules"
            ]
        );
        assert_eq!(count(1, "entry"), "1 entry");
        assert_eq!(count(2, "entry"), "2 entries");
        assert_eq!(count(2, "match"), "2 matches");
    }

    #[test]
    fn plain_text_has_no_codes() {
        let plain = Style::default();
        assert_eq!(plain.severity("warn"), "warning");
        assert_eq!(plain.place("a.py:1"), "a.py:1");
        let on = Style { on: true };
        assert_eq!(on.severity("error"), "\x1b[1;31merror\x1b[0m");
        assert_eq!(on.dim(""), "");
    }
}
