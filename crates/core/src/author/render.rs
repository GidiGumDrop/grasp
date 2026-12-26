//! The text of a new rule.

use super::draft::Draft;
use grasp_link::q;
use std::fmt::Write;

/// Objects that TypeScript code has without importing them. A call on one has no target, only
/// what it is called on.
const GLOBALS: [&str; 14] = [
    "console",
    "process",
    "document",
    "window",
    "localStorage",
    "sessionStorage",
    "navigator",
    "globalThis",
    "Math",
    "JSON",
    "Object",
    "Date",
    "Promise",
    "Reflect",
];

/// `Math` and `random` of `Math.random`, if that is a global of TypeScript.
pub fn global<'t>(lang: &str, target: &'t str) -> Option<(&'t str, &'t str)> {
    let parts = target.split_once('.').filter(|_| lang == "typescript");
    parts.filter(|(object, name)| GLOBALS.contains(object) && !name.contains('.'))
}

/// What a name stands for.
#[derive(Clone, Copy, PartialEq)]
pub enum Named {
    Function,
    Decorator,
    Base,
}

/// Something by the name that facts have for it.
pub fn exact(lang: &str, target: &str, what: Named) -> Result<String, String> {
    match (lang, what) {
        // `lib/log.sh.say` is a function of that script, and `say` a command.
        _ if target.contains('.') || lang == "bash" => Ok(target.into()),
        ("python", _) => Ok(format!("builtins.{target}")),
        ("rust", Named::Decorator) => Ok(target.into()),
        ("rust", Named::Function) => Ok(format!("std.{}", target.trim_end_matches('!'))),
        (_, Named::Function) => Err(format!(
            "`{target}` does not say where it is from: write it as module.name. What is there \
             without an import has no such name; a rule of your own can look for \
             call(At, _, _, \"{target}\")"
        )),
        _ => Err(format!(
            "`{target}` does not say where it is from: write it as module.name"
        )),
    }
}

struct Text<'d> {
    d: &'d Draft,
    p: String,
    out: String,
}

impl Text<'_> {
    fn line(&mut self, text: &str) {
        // Names a rule gives itself start with `$`.
        let text = text.replace("$ID", &q(self.d.one("--id")));
        self.out
            .push_str(&text.replace('$', &format!("{}_", self.p)));
        self.out.push('\n');
    }

    /// One fact for each thing that was said of `flag`, below what they mean.
    fn table(&mut self, about: &str, name: &str, flag: &str) {
        if self.d.has(flag) {
            let _ = writeln!(self.out, "% {about}");
            for value in self.d.all(flag) {
                let _ = writeln!(self.out, "{}_{name}({}).", self.p, q(value));
            }
        }
    }

    fn head(&mut self) {
        let id = q(self.d.one("--id"));
        self.out.push_str(
            "% Written by grasp rule new. It is yours now: change what does not fit, then run grasp test.\n\n",
        );
        let _ = writeln!(self.out, "rule({id}, {}).", self.d.one("--severity"));
        for (name, flag) in [("title", "--title"), ("why", "--why"), ("fix", "--fix")] {
            let _ = writeln!(self.out, "{name}({id}, {}).", q(self.d.one(flag)));
        }
        for glob in self.d.all("--applies") {
            let _ = writeln!(self.out, "applies({id}, {}).", q(glob));
        }
        self.out.push('\n');
    }

    /// Which modules the rule looks at.
    fn checked(&mut self) {
        self.table(
            "The rule is about these modules and what is inside them.",
            "area",
            "--within",
        );
        self.table(
            "It leaves out these modules and what is inside them.",
            "allowed",
            "--allow",
        );
        let import = self.d.one("--template") == "restricted-import";
        let mut rule = format!("$checked(M) :- module(M, _, {})", self.d.one("--lang"));
        if self.d.has("--within") {
            rule.push_str(", within(M, A), $area(A)");
        }
        if self.d.has("--allow") || import {
            rule.push_str(", not $exempt(M)");
        }
        self.line(&(rule + "."));
        if self.d.has("--allow") {
            self.line("$exempt(M) :- within(M, A), $allowed(A).");
        }
        if import {
            self.line("$exempt(M) :- within(M, T), $target(T).");
        }
    }

    fn call(&mut self) {
        let named = "What may not be called, as grasp facts --path FILE target names it.";
        self.table(named, "target", "--target");
        self.checked();
        self.line("$call(T, At) :- target(At, T), $target(T).");
        let targets = self.d.all("--target").iter();
        let globals: Vec<_> = targets
            .filter_map(|t| Some((t, global(self.d.one("--lang"), t)?)))
            .collect();
        for (target, (object, name)) in &globals {
            let _ = writeln!(
                self.out,
                "{}_global({}, {}, {}).",
                self.p,
                q(target),
                q(object),
                q(name)
            );
        }
        if !globals.is_empty() {
            self.line("$call(T, At) :- $global(T, X, N), on(At, X), call(At, _, _, N).");
        }
        self.line("% The module that the calling code is in, which can be outside any function.");
        self.line("$in(O, M) :- def(O, _, M, _).");
        self.line("$in(M, M) :- module(M, _, _).");
        self.line("\nscope($ID, M) :- $checked(M).");
        self.line("violation($ID, (O, T), At) :-\n    $call(T, At), call(At, O, _, _), $in(O, M), $checked(M).");
    }

    fn import(&mut self) {
        self.table(
            "What may not be imported: packages or modules.",
            "target",
            "--target",
        );
        self.checked();
        self.line("$import(M, T, At) :- $target(T), imports_package(M, T, At).");
        self.line("$import(M, T, At) :- $target(T), imports(M, T, At, _).");
        self.line("% Modules of this codebase that are inside one of them.");
        self.line("$import(M, T, At) :- $target(T), within(S, T), import_source(M, S, At).");
        self.line("$import(M, T, At) :- $target(T), within(S, T), imports(M, S, At, _).");
        self.line("\nscope($ID, M) :- $checked(M).");
        self.line("violation($ID, (M, T), At) :- $import(M, T, At), $checked(M).");
    }

    /// The definitions that the rule is about.
    fn subjects(&mut self) {
        self.checked();
        let mut rule = format!(
            "$subject(S, N, At) :-\n    def(S, {}, M, At), $checked(M), named(S, N), not private(N)",
            self.d.one("--kind")
        );
        if self.d.has("--inherits") {
            self.table("Only what inherits from this.", "base", "--inherits");
            match self.d.one("--lang") {
                "rust" => self.line("$heir(S) :- implements(S, B), $base(B)."),
                _ => {
                    self.line("$heir(S) :- base(S, B), $base(B).");
                    self.line("$heir(S) :- base(S, B), $heir(B).");
                }
            }
            rule.push_str(", $heir(S)");
        }
        self.line("% A name that starts with an underscore is nobody else's business.");
        self.line(&(rule + "."));
    }

    fn naming(&mut self) {
        self.table(
            "The last word of a name, in lower case.",
            "ending",
            "--ends-with",
        );
        self.subjects();
        self.line("$named_so(N) :- last_word(N, W), $ending(W).");
        self.line("\nscope($ID, S) :- $subject(S, _, _).");
        self.line("violation($ID, S, At) :- $subject(S, N, At), not $named_so(N).");
    }

    fn decorator(&mut self) {
        let named = "One of these is needed, as grasp facts --path FILE decorated names it.";
        self.table(named, "target", "--target");
        self.subjects();
        self.line("$carries(S) :- decorated(S, D), $target(D).");
        self.line("\nscope($ID, S) :- $subject(S, _, _).");
        self.line("violation($ID, S, At) :- $subject(S, _, At), not $carries(S).");
    }
}

/// The rule that a settled draft describes.
pub fn rule(d: &Draft) -> String {
    let mut text = Text {
        d,
        p: d.prefix(),
        out: String::new(),
    };
    text.head();
    match d.one("--template") {
        "restricted-call" => text.call(),
        "restricted-import" => text.import(),
        "naming" => text.naming(),
        _ => text.decorator(),
    }
    text.out
}

/// What tells which of the names in the rule there are in a codebase, as `grasp_seen`.
pub fn seen(d: &Draft) -> String {
    let mut out = String::new();
    let mut add = |text: &str| {
        out.push_str(&text.replace('$', &format!("{}_", d.prefix())));
        out.push('\n');
    };
    match d.one("--template") {
        "restricted-call" => add("grasp_seen(T) :- $call(T, _)."),
        "restricted-import" => add("grasp_seen(T) :- $import(_, T, _)."),
        "required-decorator" => add("grasp_seen(D) :- decorated(_, D), $target(D)."),
        _ => {}
    }
    for (flag, name) in [("--within", "area"), ("--allow", "allowed")] {
        if d.has(flag) {
            add(&format!("grasp_seen(A) :- within(_, A), ${name}(A)."));
        }
    }
    out
}
