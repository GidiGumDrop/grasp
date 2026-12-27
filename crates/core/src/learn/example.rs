//! Small codebases that keep or break what was learned, for `grasp test`.

use super::{Confined, Ending, Gateway, Layer, separator};

/// The words that Go keeps to itself. A directory can be called so, but no package.
const GO_WORDS: [&str; 25] = [
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
];

/// One file of an example: its path below `fixtures/`, and its text.
pub type Example = (String, String);

/// A made-up codebase in one language.
pub(crate) struct Tree {
    lang: String,
    /// `RULE/good-learned` or the like.
    dir: String,
    pub files: Vec<Example>,
}

/// `repository` as the end of a class name.
pub(crate) fn capital(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// A module that is no part of `area`, but next to it.
pub(crate) fn beside(area: &str, lang: &str) -> String {
    let sep = separator(lang);
    match area.rsplit_once(sep) {
        Some((parent, _)) => format!("{parent}{sep}a_feature"),
        None => "a_feature".into(),
    }
}

impl Tree {
    pub(super) fn new(rule: &str, case: &str, lang: &str) -> Tree {
        Tree::at(format!("{rule}/{case}-learned"), lang)
    }

    pub fn at(dir: String, lang: &str) -> Tree {
        Tree {
            lang: lang.into(),
            dir,
            files: vec![],
        }
    }

    fn put(&mut self, path: &str, text: String) {
        let path = format!("{}/{path}", self.dir);
        if self.files.iter().all(|(p, _)| *p != path) {
            self.files.push((path, text));
        }
    }

    /// Add `module` with this code in it.
    pub fn module(&mut self, module: &str, code: &str) {
        // Formatters allow no blank line at the end of a file.
        let body = match code {
            "" => String::new(),
            code => format!("{code}\n"),
        };
        match &*self.lang {
            "typescript" => self.put(&format!("{module}.ts"), body),
            "go" => {
                // Without a go.mod, a package is named for its directory.
                let rest = match module.split_once('/') {
                    Some((host, rest)) if host.contains('.') => {
                        self.put("go.mod", format!("module {host}\n"));
                        rest
                    }
                    _ => module,
                };
                let name = module.rsplit('/').next().unwrap_or(module);
                let mut name = name.replace(|c: char| !c.is_alphanumeric(), "");
                if !name.starts_with(char::is_alphabetic) || GO_WORDS.contains(&&*name) {
                    name.insert(0, 'p');
                }
                let path = format!("{rest}/{name}.go");
                let gap = if code.is_empty() { "" } else { "\n" };
                self.put(
                    path.trim_start_matches('/'),
                    format!("package {name}\n{gap}{body}"),
                );
            }
            "bash" if module.ends_with(".sh") => self.put(module, body),
            "bash" => self.put(module, format!("#!/bin/bash\n{body}")),
            "rust" => {
                let (krate, rest) = module.split_once('.').unwrap_or((module, "lib"));
                let manifest = format!("[package]\nname = \"{krate}\"\n");
                self.put(&format!("{krate}/Cargo.toml"), manifest);
                let path = format!("{krate}/src/{}.rs", rest.replace('.', "/"));
                self.put(&path, body);
            }
            _ => self.put(&format!("{}.py", module.replace('.', "/")), body),
        }
    }

    /// The statement by which `from` imports the module or package `to`.
    pub(super) fn import(&self, from: &str, to: &str, package: bool) -> String {
        match &*self.lang {
            "typescript" if package => format!("import * as it from \"{to}\";"),
            "typescript" => {
                let up = "../".repeat(from.matches('/').count());
                let up = if up.is_empty() { "./" } else { &up };
                format!("import {{ it }} from \"{up}{to}\";")
            }
            "go" => format!("import \"{to}\""),
            "bash" => format!("source \"{to}\""),
            "rust" => format!("use {}::it;", to.replace('.', "::")),
            _ => format!("import {to}"),
        }
    }
}

pub(super) fn layer(l: &Layer) -> Vec<Example> {
    let other = beside(&l.area, &l.lang);
    let mut good = Tree::new("layers", "good", &l.lang);
    good.module(&l.area, "");
    let up = good.import(&other, &l.area, false);
    good.module(&other, &up);
    let mut bad = Tree::new("layers", "bad", &l.lang);
    let down = bad.import(&l.area, &other, false);
    bad.module(&l.area, &down);
    bad.module(&other, "");
    [good.files, bad.files].concat()
}

pub(super) fn gateway(g: &Gateway) -> Vec<Example> {
    let other = beside(&g.through, &g.lang);
    let both = [("good", &g.through), ("bad", &other)].map(|(case, by)| {
        let mut t = Tree::new("gateways", case, &g.lang);
        let import = t.import(by, &g.package, true);
        t.module(by, &import);
        t.files
    });
    both.concat()
}

pub(super) fn ending(e: &Ending) -> Vec<Example> {
    let sep = if e.lang == "typescript" {
        '.'
    } else {
        separator(&e.lang)
    };
    let (module, base) = e.base.rsplit_once(sep).unwrap_or(("base", &e.base));
    let both = [
        ("good", format!("Some{}", capital(&e.word))),
        ("bad", "SomeThing".into()),
    ];
    let both = both.map(|(case, name)| {
        let mut t = Tree::new("class-names", case, &e.lang);
        let user = beside(module, &e.lang);
        if e.lang == "typescript" {
            t.module(module, &format!("export class {base} {{}}"));
            let import = t.import(&user, module, false).replace("it", base);
            let class = format!("export class {name} extends {base} {{}}");
            t.module(&user, &format!("{import}\n{class}"));
        } else {
            t.module(module, &format!("class {base}: ..."));
            let class = format!("class {name}({base}): ...");
            t.module(&user, &format!("from {module} import {base}\n{class}"));
        }
        t.files
    });
    both.concat()
}

/// Code that does `what`.
fn doing(what: &str, lang: &str) -> &'static str {
    match (what, lang) {
        ("env", "python") => "import os\nHOME = os.environ.get(\"HOME\")",
        ("env", "typescript") => "export const home = process.env.HOME;",
        ("env", "go") => "import \"os\"\n\nvar Home = os.Getenv(\"HOME\")",
        ("env", _) => "pub fn home() -> Option<String> {\n    std::env::var(\"HOME\").ok()\n}",
        ("process", "python") => "import subprocess\nsubprocess.run([\"true\"])",
        ("process", "typescript") => {
            "import { spawn } from \"child_process\";\nspawn(\"true\", []);"
        }
        ("process", "go") => "import \"os/exec\"\n\nvar Cmd = exec.Command(\"true\")",
        ("process", _) => {
            "pub fn go() {\n    let _ = std::process::Command::new(\"true\").status();\n}"
        }
        (_, "python") => "print(\"here\")",
        (_, "typescript") => "console.log(\"here\");",
        (_, "go") => "import \"fmt\"\n\nfunc Show() {\n\tfmt.Println(\"here\")\n}",
        _ => "pub fn show() {\n    println!(\"here\");\n}",
    }
}

pub(super) fn confined(rule: &str, c: &Confined) -> Vec<Example> {
    let code = doing(&c.what, &c.lang);
    let mut good = Tree::new(rule, "good", &c.lang);
    let plain = match &*c.lang {
        "python" => "x = 1",
        "typescript" => "export const x = 1;",
        "go" => "const X = 1",
        _ => "pub const X: u8 = 1;",
    };
    // A Go module has one name, so all of an example has to be in it.
    let feature = match (&*c.lang, c.only_in.first()) {
        ("go", Some(place)) => &beside(place, "go"),
        ("go", None) => "example.com/a_feature",
        _ => "a_feature",
    };
    good.module(feature, plain);
    if let Some(place) = c.only_in.first() {
        good.module(place, code);
    }
    let mut bad = Tree::new(rule, "bad", &c.lang);
    bad.module(feature, code);
    [good.files, bad.files].concat()
}
