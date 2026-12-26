//! Commands: what is called, with what, and what that runs in turn.

use super::Walk;
use super::values::is_split;
use super::*;
use crate::places::{Place, normal};
use crate::runners::Runs;
use crate::words::literal;
use grasp_ir::canonical_path;

/// Where the system keeps its commands: `/usr/bin/rm` is `rm`.
const SYSTEM: [&str; 8] = [
    "/bin/",
    "/sbin/",
    "/usr/bin/",
    "/usr/sbin/",
    "/usr/local/bin/",
    "/usr/local/sbin/",
    "/opt/homebrew/bin/",
    "/usr/bin/env/",
];

const COMPARES: [&str; 12] = [
    "=", "==", "!=", "=~", "-eq", "-ne", "-lt", "-le", "-gt", "-ge", "<", ">",
];

/// Whether a command asserts something, and strongly: that a value is the expected one.
fn assertion(name: &str, words: &[Node]) -> Option<bool> {
    match name {
        "[" | "[[" | "test" => Some(words.iter().any(|w| COMPARES.contains(&w.text()))),
        "((" | "diff" | "cmp" => Some(true),
        "fail" | "grep" => Some(false),
        _ => {
            let says = name
                .strip_prefix("assert")
                .or(name.strip_prefix("refute"))?;
            let says = says.trim_start_matches('_').to_ascii_lowercase();
            let strong = [
                "equal", "output", "line", "same", "contains", "match", "regex",
            ];
            Some(strong.iter().any(|s| says.contains(s)))
        }
    }
}

/// The letters after which a command takes the rest of the word for a value.
const VALUED: [(&str, &str); 5] = [
    ("curl", "AbcCdDeEFhHKmoPQrtTuUwxXyYz"),
    ("wget", "aADBeiIloOPQRtTUwX"),
    ("ssh", "bcDEeFIiJLlmOopQRSWw"),
    ("cut", "bcdf"),
    ("sort", "kSTot"),
];

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<'s> Walk<'s> {
    pub(super) fn simple(&mut self, n: Node, status: Status) -> Vec<Site> {
        let (mut words, mut sets) = (vec![], vec![]);
        for part in n.children() {
            match part.kind() {
                Kind::Assign if words.is_empty() => sets.push(part),
                Kind::Word | Kind::Assign => words.push(part),
                _ => {}
            }
        }
        let calls = if words.is_empty() {
            for x in sets {
                self.assign(x, Declared::default(), status);
            }
            vec![]
        } else {
            sets.iter().for_each(|x| self.expansions(*x));
            self.function.size += 1;
            let calls = self.call(&words, status);
            self.settings(&sets, calls[0]);
            calls
        };
        for r in n.children().filter(|c| c.kind() == Kind::Redirect) {
            self.redirect(r, calls.first().copied());
            self.expansions(r);
        }
        n.children()
            .filter(|c| c.kind() == Kind::Heredoc)
            .for_each(|h| self.expansions(h));
        calls
    }

    /// `A=1 cmd` gives the command `A`, which is an argument by that name.
    fn settings(&mut self, sets: &[Node], site: Site) {
        if !self.want.has(Want::ARGS) {
            return;
        }
        let args = sets.iter().filter_map(|x| self.setting(*x));
        let args: Vec<_> = args.collect();
        let call = self.ir.calls.iter_mut().rev().find(|c| c.site == site.1);
        if let Some(call) = call {
            call.args.extend(args);
        }
    }

    /// The name and the value of `a=1`.
    fn setting(&mut self, n: Node) -> Option<(ArgKey<Sym>, Expr)> {
        let name = self.names.get(n.get(Field::Name)?.text());
        let value = match n.get(Field::Value) {
            Some(value) => self.expr(value),
            None => Expr::Str(grasp_ir::PyStr::from_utf8("")),
        };
        Some((ArgKey::Kw(name), value))
    }

    fn redirect(&mut self, n: Node, site: Option<Site>) {
        if let (Some(op), Some(to), Some(site)) = (n.first(), n.last(), site)
            && self.want.has(Want::ARGS)
        {
            let op = self.names.get(op.text());
            let to = self.expr(to);
            self.ir.redirects.push((site.0, site.1, op, to));
        }
    }

    /// What a command is called, and what that names.
    fn callee(&mut self, n: Node) -> (String, Expr) {
        let written = Self::written(n);
        let name = basename(&written).to_string();
        let target = match literal(n) {
            Some(text) if text == "." => "source".into(),
            Some(text)
                if SYSTEM
                    .iter()
                    .any(|dir| text.strip_prefix(dir) == Some(&name)) =>
            {
                name.clone()
            }
            Some(text) if text.contains('/') && !text.starts_with('/') => {
                normal(&text).unwrap_or(text)
            }
            Some(text) => text,
            None => match self.places.of(n) {
                Some(Place::Known(path)) if !path.is_empty() => path,
                // The linker knows whether there is such a file.
                Some(Place::Below(path)) if path.starts_with('/') => format!("${path}"),
                _ => return (written, Expr::Unknown),
            },
        };
        (name, Expr::Name(self.names.get(&target)))
    }

    /// Reads the command that `words` are, and whatever it runs.
    fn call(&mut self, words: &[Node], status: Status) -> Vec<Site> {
        let first = words[0];
        let site = (first.line(), self.sites.of(first));
        let (name, func) = self.callee(first);
        self.effects(&name, words);
        for w in words {
            // Declarations have read theirs.
            if w.kind() != Kind::Assign || !variables::declares(&name) {
                self.expansions(*w);
            }
        }
        if !matches!(&name[..], "return" | "exit" | "exec" | "break" | "continue") {
            self.unseen(site, status);
        }
        self.note(&name, words, site);
        let runs = self.runs(&name, words);
        self.push_call(site, &name, func, words, runs);
        let mut out = vec![site];
        // What a function makes of a failure is its own matter.
        let status = match self.wrappers.contains_key(&name) {
            true => Status::Used,
            false => status,
        };
        out.extend(self.run_by(runs, words, status, site));
        out
    }

    fn push_call(&mut self, site: Site, name: &str, func: Expr, words: &[Node], runs: Runs) {
        let args = match self.want.0 & (Want::ARGS | Want::FLOW) != 0 {
            true => self.args(site, name, &words[1..], runs),
            false => vec![],
        };
        let name = self.names.get(name);
        self.ir.names.insert(name);
        if self.want.has(Want::CALLS) {
            self.ir.calls.push(Call {
                site: site.1,
                line: site.0,
                owner: self.owner,
                ctx: "body",
                param: None,
                name,
                func,
                args,
                scope: self.owner,
            });
        }
    }

    fn args(
        &mut self,
        site: Site,
        name: &str,
        words: &[Node],
        runs: Runs,
    ) -> Vec<(ArgKey<Sym>, Expr)> {
        let mut out = vec![];
        // `-f` in `[ -f x ]` is no option.
        let mut options = !matches!(name, "[" | "[[" | "test" | "((" | "echo" | "printf");
        for (i, w) in words.iter().enumerate() {
            let value = self.expr(*w);
            out.push((ArgKey::Pos(i), value));
            if w.kind() == Kind::Assign {
                out.extend(self.setting(*w));
            }
            if is_split(*w) {
                self.ir.unquoted.push((site.0, site.1, i as u32));
            }
            if self.want.has(Want::FLOW) {
                let to = format!("input({},{i})", self.at(site));
                let from = self.sources(*w);
                grasp_syntax::flow::push_flows(&mut self.ir, &to, from);
            }
            let text = Self::written(*w);
            options &= text != "--";
            if options && text.starts_with('-') && text.len() > 1 && !runs.has(i + 1) {
                self.option(name, &text, *w, &mut out);
            }
        }
        out
    }

    /// An option under its name: `--to=x`, and `-r` of `-rf`.
    fn option(&mut self, of: &str, text: &str, w: Node, out: &mut Vec<(ArgKey<Sym>, Expr)>) {
        let (name, value) = match text.split_once('=') {
            Some((name, value)) if text.starts_with("--") => {
                let value = match literal(w) {
                    Some(_) => Expr::Str(grasp_ir::PyStr::from_utf8(value)),
                    None => Expr::Unknown,
                };
                (name, value)
            }
            _ => (text, Expr::None),
        };
        let mut add = |name: &str, value| {
            let key = ArgKey::Kw(self.names.get(name));
            if out.iter().all(|(k, _)| *k != key) {
                out.push((key, value));
            }
        };
        add(name, value);
        // Those of `find` are words: `-print`.
        if !text.starts_with("--") && of != "find" {
            let letters = text[1..].chars().take_while(char::is_ascii_alphabetic);
            for c in letters {
                add(&format!("-{c}"), Expr::None);
                // What follows is its value: `-XPOST`.
                if VALUED
                    .iter()
                    .any(|(name, cs)| *name == of && cs.contains(c))
                {
                    break;
                }
            }
        }
    }

    /// `[[ .. ]]` and `(( .. ))`, which are calls of commands by these names.
    pub(super) fn test_command(&mut self, n: Node, status: Status) -> Vec<Site> {
        let site = (n.line(), self.sites.of(n));
        self.function.size += 1;
        self.unseen(site, status);
        let words: Vec<Node> = match n.kind() {
            Kind::Bracket => n.children().filter(|c| c.kind() != Kind::Heredoc).collect(),
            _ => vec![],
        };
        self.expansions(n);
        let name = if n.kind() == Kind::Bracket {
            "[["
        } else {
            "(("
        };
        if name == "((" {
            self.computed(n);
        }
        self.count_assertion(name, &words);
        let id = self.names.get(name);
        let mut args = vec![];
        if self.want.0 & (Want::ARGS | Want::FLOW) != 0 {
            match n.kind() {
                Kind::Bracket => args = self.args(site, name, &words, Runs::Nothing),
                _ => {
                    let inside = n.text().trim_start_matches('(').trim_end_matches(')');
                    let text = Expr::Str(grasp_ir::PyStr::from_utf8(inside.trim()));
                    args.push((ArgKey::Pos(0), text));
                }
            }
        }
        if self.want.has(Want::CALLS) {
            self.ir.calls.push(Call {
                site: site.1,
                line: site.0,
                owner: self.owner,
                ctx: "body",
                param: None,
                name: id,
                func: Expr::Name(id),
                args,
                scope: self.owner,
            });
        }
        vec![site]
    }

    fn count_assertion(&mut self, name: &str, words: &[Node]) {
        match assertion(name, words) {
            Some(true) => self.function.asserts.0 += 1,
            Some(false) => self.function.asserts.1 += 1,
            // Bats fails a test when any command does.
            None if self.ir.path.ends_with(".bats")
                && !matches!(name, "run" | "skip" | "echo" | "load") =>
            {
                self.function.asserts.1 += 1;
            }
            None => {}
        }
    }

    /// What rules want to know of particular commands.
    fn note(&mut self, name: &str, words: &[Node], site: Site) {
        self.count_assertion(name, words);
        self.function.skipped |= name == "skip";
        let expands = |w: &Node| literal(*w).is_none();
        match name {
            "eval" if words.iter().any(expands) => self.dynamic(site, "eval"),
            "source" | "." if words.len() > 1 => self.source(words[1], site),
            "curl" | "wget" => self.request(name, &words[1..], site),
            "return"
                if words.get(1).is_some_and(|w| w.text().contains("$?"))
                    && self.want.has(Want::PROPAGATES) =>
            {
                self.ir.propagates.push((self.owner, site.0));
            }
            "echo" | "printf" if self.in_function() && self.want.has(Want::FLOW) => {
                // What a function prints is what `$(..)` around it gives.
                let to = format!("ret({})", quote(&self.names[self.owner]));
                for w in &words[1..] {
                    let from = self.sources(*w);
                    grasp_syntax::flow::push_flows(&mut self.ir, &to, from);
                }
            }
            _ => {}
        }
    }

    fn dynamic(&mut self, site: Site, what: &'static str) {
        if self.want.has(Want::DYNAMIC) {
            self.ir.dynamic.push((site.0, site.1, what));
        }
    }

    /// `source x`: everything x defines is defined here. Where a path is only known when the
    /// script runs, it is looked for from the top of the repository and next to the script.
    fn source(&mut self, n: Node, site: Site) {
        let written = Self::written(n);
        let below = |w: &Self, path: &str| {
            let path = path.trim_start_matches('/');
            [normal(path), w.places.beside(path)]
        };
        let found = match self.places.of(n) {
            Some(Place::Known(path)) => [Some(path), None],
            Some(Place::Relative(path)) if !path.starts_with('/') => below(self, &path),
            Some(Place::Below(path)) if !path.is_empty() => below(self, &path),
            _ => [None, None],
        };
        let mut found: Vec<String> = found.into_iter().flatten().collect();
        found.retain(|p| !p.is_empty());
        found.dedup();
        if found.is_empty() && literal(n).is_none() {
            self.dynamic(site, "dynamic_import");
        }
        let source = self.names.get(&written);
        for path in found.iter().map(|p| self.names.get(p)).collect::<Vec<_>>() {
            self.ir.stars.push(path);
            self.import(path, source, site);
        }
        if found.is_empty() {
            self.import(source, source, site);
        }
    }

    fn import(&mut self, target: Sym, source: Sym, site: Site) {
        self.ir.imports.push(Import {
            target,
            line: site.0,
            nested: self.in_function(),
            local: source,
            source,
            module: None,
        });
    }

    fn request(&mut self, name: &str, words: &[Node], site: Site) {
        if !self.want.has(Want::REQUESTS) {
            return;
        }
        let words: Vec<String> = words.iter().map(|w| Self::written(*w)).collect();
        let after = |options: &[&str]| {
            let at = words.iter().position(|w| options.contains(&&w[..]))?;
            words.get(at + 1)
        };
        let sends = |w: &String| {
            let short = name == "curl" && matches!(&w[..], "-d" | "-F");
            short
                || ["--data", "--form", "--json", "--post-"]
                    .iter()
                    .any(|o| w.starts_with(o))
        };
        let glued = words.iter().find_map(|w| w.strip_prefix("-X"));
        let glued = glued.filter(|m| name == "curl" && !m.is_empty());
        let method = match glued.or(after(&["-X", "--request"]).map(String::as_str)) {
            Some(method) => method.to_ascii_lowercase(),
            None if words.iter().any(sends) => "post".into(),
            None => "get".into(),
        };
        let path = words.iter().enumerate().find_map(|(i, w)| {
            let value = i > 0 && words[i - 1].starts_with('-');
            match w.split_once("://") {
                Some((_, rest)) => Some(rest.split_once('/').map_or("", |r| r.1)),
                None if w.starts_with('$') && !value => w.split_once('/').map(|r| r.1),
                None => None,
            }
        });
        if let Some(path) = path {
            let parts = path.split('?').next().unwrap_or(path).split('/');
            let parts: Vec<&str> = parts
                .map(|p| if p.starts_with('$') { "{}" } else { p })
                .collect();
            let path = canonical_path(&format!("/{}", parts.join("/")));
            self.ir.requests.push((site.0, site.1, method, path));
        }
    }

    /// Reads the command that this one runs.
    fn run_by(&mut self, runs: Runs, words: &[Node], status: Status, site: Site) -> Vec<Site> {
        match runs {
            Runs::Nothing => vec![],
            // `run` of Bats keeps the status for the test to look at.
            Runs::Words(from, to) => self.call(&words[from..to], status),
            Runs::Text(i) => {
                self.script(words[i], status);
                vec![]
            }
            Runs::File(i) => {
                let inner = (words[i].line(), self.sites.of(words[i]));
                let (name, func) = self.callee(words[i]);
                if inner != site {
                    self.push_call(inner, &name, func, &words[i..], Runs::Nothing);
                }
                vec![inner]
            }
        }
    }

    /// Reads a script that is written inside this one, when it is there to read: in quotes, with
    /// nothing expanded in it.
    fn script(&mut self, n: Node, status: Status) {
        let Some(part) = n.first().filter(|_| n.children().count() == 1) else {
            return;
        };
        let (start, end) = match part.kind() {
            Kind::Single => (part.start() + 1, part.end() - 1),
            Kind::Double if part.children().all(|p| p.kind() == Kind::Plain) => {
                (part.start() + 1, part.end() - 1)
            }
            Kind::Plain => (part.start(), part.end()),
            _ => return,
        };
        let (start, end) = (start as usize, end as usize);
        if part.kind() == Kind::Double && self.src[start..end].contains('\\') {
            return;
        }
        if let Ok(tree) = crate::parse::part(self.src, start, end) {
            // Its `$1` is its own.
            let shifted = self.function.shifted.take();
            self.list(tree.root(), status);
            self.function.shifted = shifted;
        }
    }
}
