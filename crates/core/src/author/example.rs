//! Code that keeps a new rule and code that breaks it. How something is reached differs by
//! language and by what it is, so there are several ways to write each example, and whoever
//! asks takes the first that the rule agrees with.

use super::draft::Draft;
use super::render::global;
use crate::learn::example::{Example, Tree, beside, capital};
use crate::learn::separator;

/// Ways to reach a name, the plainest first.
const WAYS: usize = 4;

/// How code gets at something defined elsewhere.
struct Reach {
    /// The import it takes.
    import: String,
    /// What it is called then.
    name: String,
    /// A file it is imported from, if that has to be there.
    from: Option<(String, String)>,
}

/// `module` and `rest` of a symbol. In TypeScript and Go a module can have a `.` in its path.
fn split<'t>(lang: &str, symbol: &'t str) -> Option<(&'t str, &'t str)> {
    match separator(lang) {
        // The name of a script has its extension.
        '/' if lang == "bash" => symbol.rsplit_once('.').filter(|(m, _)| m.contains('/')),
        '/' => {
            let file = symbol.rfind('/').map_or(0, |i| i + 1);
            let dot = file + symbol[file..].find('.')?;
            Some((&symbol[..dot], &symbol[dot + 1..]))
        }
        _ => symbol.rsplit_once('.'),
    }
}

fn is_type(name: &str) -> bool {
    name.starts_with(|c: char| c.is_uppercase())
}

/// How a TypeScript file imports from one of the same codebase.
fn relative(from: &str, to: &str) -> String {
    match from.matches('/').count() {
        0 => format!("./{to}"),
        n => format!("{}{to}", "../".repeat(n)),
    }
}

struct Writer<'d> {
    d: &'d Draft,
    lang: &'d str,
    /// Modules of the codebase, for what has to be imported by where it is.
    local: &'d dyn Fn(&str) -> bool,
    /// Which way to reach what is elsewhere.
    way: usize,
    /// The module that has the code.
    here: String,
}

impl Writer<'_> {
    /// The current way to get at `symbol`, if there is one.
    fn reach(&self, symbol: &str) -> Option<Reach> {
        let reach = |import: String, name: String| {
            Some(Reach {
                import,
                name,
                from: None,
            })
        };
        match self.lang {
            "python" => {
                let (module, name) = split(self.lang, symbol)?;
                if module == "builtins" {
                    return (self.way == 0).then(|| reach(String::new(), name.into()))?;
                }
                let of_type = module.rsplit_once('.').filter(|(_, last)| is_type(last));
                match (self.way, of_type) {
                    (0, Some((from, of))) => {
                        reach(format!("from {from} import {of}"), format!("{of}.{name}"))
                    }
                    (0, None) => reach(format!("from {module} import {name}"), name.into()),
                    (1, _) => reach(format!("import {module}"), format!("{module}.{name}")),
                    _ => None,
                }
            }
            "typescript" => self.reach_typescript(symbol),
            "bash" => {
                let from = split(self.lang, symbol);
                let import = from.map(|(module, _)| format!("source \"{module}\""));
                (self.way == 0).then(|| Reach {
                    import: import.unwrap_or_default(),
                    name: from.map_or(symbol, |(_, name)| name).into(),
                    from: from.map(|(m, name)| (m.into(), format!("{name}() {{\n  :\n}}"))),
                })
            }
            "go" => {
                let (module, name) = split(self.lang, symbol)?;
                let last = module.rsplit('/').next()?;
                match self.way {
                    0 => reach(format!("import \"{module}\""), format!("{last}.{name}")),
                    1 => reach(format!("import it \"{module}\""), format!("it.{name}")),
                    _ => None,
                }
            }
            _ => {
                let path = self.path(symbol);
                let macro_name = symbol.strip_prefix("std.").filter(|n| !n.contains('.'));
                if path.starts_with("crate::") && self.way == 0 {
                    let (module, name) = split(self.lang, symbol)?;
                    return Some(Reach {
                        import: String::new(),
                        name: path,
                        from: Some((module.into(), format!("pub fn {name}() {{}}"))),
                    });
                }
                match (self.way, macro_name) {
                    (0, Some(name)) => reach(String::new(), format!("{name}!")),
                    (0, None) | (1, _) => reach(String::new(), path),
                    _ => None,
                }
            }
        }
    }

    /// How Rust code here names `symbol`: from `crate` on if that is where it is.
    fn path(&self, symbol: &str) -> String {
        let own = self.here.split('.').next().unwrap_or_default();
        let path = match symbol.split_once('.') {
            Some((of, rest)) if of == own => format!("crate.{rest}"),
            _ => symbol.into(),
        };
        path.replace('.', "::")
    }

    fn reach_typescript(&self, symbol: &str) -> Option<Reach> {
        if global(self.lang, symbol).is_some() {
            return (self.way == 0).then(|| Reach {
                import: String::new(),
                name: symbol.into(),
                from: None,
            });
        }
        let (module, name) = split(self.lang, symbol)?;
        let first = name.split('.').next().unwrap_or(name);
        let local = (self.local)(module);
        let path = match local {
            true => relative(&self.here, module),
            false => module.into(),
        };
        let import = match self.way {
            0 => format!("import {{ {first} }} from \"{path}\";"),
            1 => format!("import {first} from \"{path}\";"),
            _ => return None,
        };
        let made = match is_type(first) {
            true => format!("export class {first} {{}}"),
            false => format!("export function {first}() {{}}"),
        };
        Some(Reach {
            import,
            name: name.into(),
            from: local.then(|| (module.into(), made)),
        })
    }

    /// Code that does `calls`, or nothing in particular.
    fn function(&self, import: &str, calls: &str) -> String {
        let import = match import {
            "" => String::new(),
            one if self.lang == "python" => format!("{one}\n\n\n"),
            one => format!("{one}\n\n"),
        };
        let body = match (self.lang, calls) {
            ("python", "") => "def run():\n    return 1".into(),
            ("python", x) => format!("def run():\n    {x}"),
            ("typescript", "") => "export function run() {\n  return 1;\n}".into(),
            ("typescript", x) => format!("export function run() {{\n  {x};\n}}"),
            ("go", "") => "func Run() int {\n\treturn 1\n}".into(),
            ("go", x) => format!("func Run() {{\n\t{x}\n}}"),
            ("bash", "") => "run() {\n  return 0\n}".into(),
            ("bash", x) => format!("run() {{\n  {}\n}}", x.trim_end_matches("()")),
            (_, "") => "pub fn run() -> u8 {\n    1\n}".into(),
            (_, x) => format!("pub fn run() {{\n    {x};\n}}"),
        };
        import + &body
    }

    /// Code that imports the package or module `name`.
    fn import(&self, name: &str) -> Option<Reach> {
        let local = (self.local)(name);
        let import = match (self.lang, self.way) {
            ("python", 0) => format!("import {name}"),
            ("typescript", 0) if local => {
                format!("import {{ it }} from \"{}\";", relative(&self.here, name))
            }
            ("typescript", 0) => format!("import * as it from \"{name}\";"),
            ("go", 0) => format!("import _ \"{name}\""),
            ("bash", 0) => format!("source \"{name}\""),
            ("go", 1) => format!("import \"{name}\""),
            ("rust", 0) => format!("use {}::it;", self.path(name).replace('-', "_")),
            ("rust", 1) => format!("use {};", self.path(name)),
            _ => return None,
        };
        let stub = || (name.to_string(), "export const it = 1;".to_string());
        Some(Reach {
            import,
            name: String::new(),
            from: (local && self.lang == "typescript").then(stub),
        })
    }

    /// A definition of the kind that the rule is about, its name ending in `last`, with what it
    /// has to inherit, and with `decorator` on it.
    fn definition(&self, last: &str, decorator: Option<&str>) -> Option<Vec<(String, String)>> {
        let kind = self.d.one("--kind");
        let inherits = self.d.one("--inherits");
        let base = match inherits {
            "" => None,
            base => Some(self.reach(base)?),
        };
        let mark = match decorator {
            Some(d) => Some(self.mark(d)?),
            None => None,
        };
        let on = mark.as_ref().map_or("", |m| m.name.as_str());
        let of = base.as_ref().map_or("", |b| b.name.as_str());
        let code = match self.lang {
            "python" => python(kind, last, on, of),
            "typescript" => typescript(kind, last, of),
            "go" => go(kind, last),
            "bash" => format!("some_{last}() {{\n  return 0\n}}"),
            _ => rust(kind, last, on, of),
        };
        let (mut imports, mut files) = (vec![], vec![]);
        for reach in [base, mark].into_iter().flatten() {
            if !reach.import.is_empty() && !imports.contains(&reach.import) {
                imports.push(reach.import);
            }
            files.extend(reach.from);
        }
        let gap = match (imports.is_empty(), self.lang) {
            (true, _) => "",
            (_, "python") => "\n\n\n",
            _ => "\n\n",
        };
        files.insert(0, (self.here.clone(), imports.join("\n") + gap + &code));
        Some(files)
    }

    /// A decorator as it is written above a definition: `@name` or `#[name]`.
    fn mark(&self, decorator: &str) -> Option<Reach> {
        if self.lang == "rust" {
            let path = decorator.replace('.', "::");
            let name = match decorator {
                "derive" => "#[derive(Debug)]".into(),
                _ => format!("#[{path}]"),
            };
            return Some(Reach {
                import: String::new(),
                name,
                from: None,
            });
        }
        let mut reach = self.reach(decorator)?;
        reach.name = format!("@{}", reach.name);
        Some(reach)
    }
}

/// `text` on a line of its own, if there is any.
fn above(text: &str, indent: &str) -> String {
    match text {
        "" => String::new(),
        _ => format!("{text}\n{indent}"),
    }
}

fn python(kind: &str, last: &str, on: &str, of: &str) -> String {
    let of = if of.is_empty() {
        of
    } else {
        &format!("({of})")
    };
    match kind {
        "class" => format!(
            "{}class Some{}{of}:\n    pass",
            above(on, ""),
            capital(last)
        ),
        "method" => format!(
            "class Holder:\n    {}def some_{last}(self):\n        return 1",
            above(on, "    ")
        ),
        _ => format!("{}def some_{last}():\n    return 1", above(on, "")),
    }
}

fn typescript(kind: &str, last: &str, of: &str) -> String {
    let last = capital(last);
    let of = if of.is_empty() {
        of
    } else {
        &format!(" extends {of}")
    };
    match kind {
        "class" => format!("export class Some{last}{of} {{}}"),
        "method" => {
            format!("export class Holder {{\n  some{last}() {{\n    return 1;\n  }}\n}}")
        }
        _ => format!("export function some{last}() {{\n  return 1;\n}}"),
    }
}

fn go(kind: &str, last: &str) -> String {
    let last = capital(last);
    match kind {
        "struct" => format!("type Some{last} struct{{}}"),
        "interface" => format!("type Some{last} interface{{}}"),
        "method" => {
            format!("type Holder struct{{}}\n\nfunc (h Holder) Some{last}() int {{\n\treturn 1\n}}")
        }
        _ => format!("func Some{last}() int {{\n\treturn 1\n}}"),
    }
}

fn rust(kind: &str, last: &str, on: &str, of: &str) -> String {
    let name = format!("Some{}", capital(last));
    let of = match of {
        "" => String::new(),
        _ => format!("\n\nimpl {of} for {name} {{}}"),
    };
    let top = above(on, "");
    match kind {
        "struct" => format!("{top}pub struct {name};{of}"),
        "enum" => format!("{top}pub enum {name} {{\n    One,\n}}{of}"),
        "interface" => format!("{top}pub trait {name} {{}}"),
        "method" => format!(
            "pub struct Holder;\n\nimpl Holder {{\n    {}pub fn some_{last}(&self) -> u8 {{\n        1\n    }}\n}}",
            above(on, "    ")
        ),
        _ => format!("{top}pub fn some_{last}() -> u8 {{\n    1\n}}"),
    }
}

/// Where code goes that the rule is about.
fn place(d: &Draft, lang: &str) -> String {
    let feature = "a_feature";
    match (d.all("--within").first(), d.all("--allow").first()) {
        (Some(area), _) => format!("{area}{}{feature}", separator(lang)),
        (_, Some(allowed)) => beside(allowed, lang),
        _ if lang == "go" => format!("example.com/{feature}"),
        _ => feature.into(),
    }
}

type Module = (String, String);

/// The modules of a good and a bad example, written one way.
fn modules(w: &Writer) -> Option<[Vec<Module>; 2]> {
    let d = w.d;
    let target = d.one("--target");
    match d.one("--template") {
        "naming" => {
            let ends = d.one("--ends-with");
            let other = match d.all("--ends-with").contains(&"thing".to_string()) {
                true => "stuff",
                false => "thing",
            };
            Some([w.definition(ends, None)?, w.definition(other, None)?])
        }
        "required-decorator" => Some([
            w.definition("thing", Some(target))?,
            w.definition("thing", None)?,
        ]),
        template => {
            // What breaks the rule, written where `w` is.
            let doing = |w: &Writer| {
                let (reach, code) = match template {
                    "restricted-call" => {
                        let reach = w.reach(target)?;
                        let code = w.function(&reach.import, &format!("{}()", reach.name));
                        (reach, code)
                    }
                    _ => {
                        let reach = w.import(target)?;
                        let code = w.function(&reach.import, "");
                        (reach, code)
                    }
                };
                let mut files = vec![(w.here.clone(), code)];
                files.extend(reach.from);
                Some(files)
            };
            let bad = doing(w)?;
            let mut good = vec![(w.here.clone(), w.function("", ""))];
            if let Some(allowed) = d.all("--allow").first() {
                let there = Writer {
                    here: allowed.clone(),
                    ..*w
                };
                good.extend(doing(&there)?);
            }
            Some([good, bad])
        }
    }
}

/// A good and a bad example for the rule that `d` describes, in every way there is to write
/// them. `local` tells which modules are part of the codebase.
pub fn pairs(d: &Draft, local: &dyn Fn(&str) -> bool) -> Vec<[Vec<Example>; 2]> {
    let (lang, id) = (d.one("--lang"), d.one("--id"));
    let tree = |case: &str, all: Vec<Module>| {
        let mut t = Tree::at(format!("{id}/{case}-example"), lang);
        for (module, code) in &all {
            t.module(module, code);
        }
        t.files
    };
    let ways = (0..WAYS).filter_map(|way| {
        modules(&Writer {
            d,
            lang,
            local,
            way,
            here: place(d, lang),
        })
    });
    ways.map(|[good, bad]| [tree("good", good), tree("bad", bad)])
        .collect()
}
