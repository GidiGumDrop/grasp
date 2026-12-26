//! Shell scripts to grasp IR (docs/schema.md).

mod parse;
mod places;
mod runners;
mod walk;
mod words;

use grasp_ir::{Ir, Numbered, Want};
use parse::{Kind, Node};
use std::collections::BTreeMap;

/// Whether a file of this name is a shell script.
pub fn is_source(path: &str) -> bool {
    [".sh", ".bash", ".bats"].iter().any(|e| path.ends_with(e))
}

/// Whether what a script begins with says that a shell is to run it that this reads.
fn is_shell(shebang: &str) -> bool {
    matches!(
        grasp_ir::interpreter(shebang),
        "sh" | "bash" | "dash" | "ash" | "ksh" | "mksh" | "bats"
    )
}

/// Whether the first lines of a file whose name does not tell say that it is a shell script.
pub fn is_script(head: &str) -> bool {
    let first = head.lines().next().unwrap_or("");
    match first.strip_prefix("#!") {
        Some(shebang) => is_shell(shebang),
        None => first.starts_with("# shellcheck shell="),
    }
}

/// The IR of the script at `path`, with its names in a table. A script is a module by its path.
pub fn read(path: &str, source: &[u8], want: Want) -> Numbered {
    // A shell does not mind bytes that are no text.
    let text = String::from_utf8_lossy(source);
    let mut file = Numbered::empty(path, path, "bash", None);
    file.ir.shebang = grasp_ir::shebang(source);
    file.ir.lines = text.lines().count() as u32;
    // A `.sh` file may be written for another shell, whose syntax is another.
    if file.ir.shebang.as_deref().is_some_and(|s| !is_shell(s)) {
        return file;
    }
    let tree = match parse::parse(&text) {
        Ok(t) => t,
        Err(line) => {
            let error = format!("SyntaxError: line {line}");
            return Numbered::empty(path, path, "bash", Some(error));
        }
    };
    let mut file = grasp_syntax::deep(|| walk::Walk::run(file, &text, tree.root(), want));
    if want.has(Want::NAMES) {
        mention(&mut file, &text, tree.comments(0, u32::MAX));
    }
    file
}

pub fn parse_many_with(files: &[(String, Vec<u8>)], want: Want) -> Vec<Ir> {
    grasp_syntax::par_map(files, |(p, s)| read(p, s, want).text())
}

/// What a name begins or ends with where the rest is put in: `do_` of `"do_$1"` and `do_"$1"`.
fn halves<'t>(code: &'t str, before: &mut Vec<&'t str>, after: &mut Vec<&'t str>) {
    let is_name = |c: char| c.is_alphanumeric() || "_-:.".contains(c);
    let joins = |c: char| matches!(c, '_' | '-' | ':' | '.');
    for (i, _) in code.match_indices('$') {
        let half = code[..i]
            .trim_end_matches('"')
            .rsplit(|c| !is_name(c))
            .next()
            .unwrap_or("");
        if half.len() > 2 && half.ends_with(joins) {
            before.push(half);
        }
    }
    for (i, _) in code.match_indices('}') {
        let half = code[i + 1..]
            .trim_start_matches('"')
            .split(|c| !is_name(c))
            .next()
            .unwrap_or("");
        if half.len() > 2 && half.starts_with(joins) {
            after.push(half);
        }
    }
}

/// Notes the names the script uses: any word outside a comment, once more than the script defines
/// it. Names of functions can have a `-` or a `:` in them.
fn mention(file: &mut Numbered, text: &str, comments: &[(u32, u32)]) {
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    let ends = comments.iter().map(|c| c.1 as usize);
    let starts = comments.iter().map(|c| c.0 as usize);
    let code = std::iter::once(0)
        .chain(ends)
        .zip(starts.chain([text.len()]));
    let (mut before, mut after) = (vec![], vec![]);
    for part in code.filter_map(|(from, to)| text.get(from..to)) {
        halves(part, &mut before, &mut after);
        let words = part.split(|c: char| c.is_whitespace() || "$(){};|&<>'\"`=/,[]".contains(c));
        for word in words.filter(|w| !w.is_empty()) {
            *times.entry(word).or_default() += 1;
            let names = word.split(|c: char| c != '_' && !c.is_alphanumeric());
            for name in names.filter(|n| !n.is_empty() && *n != word) {
                *times.entry(name).or_default() += 1;
            }
        }
    }
    let module = file.ir.module;
    let mut used = vec![];
    for d in &file.ir.defs {
        let name = file.names[d.sym].strip_prefix(&file.names[module]);
        let name = name.map_or("", |n| n.trim_start_matches('.'));
        if let Some(n) = times.get_mut(name) {
            *n -= 1;
        }
        let half =
            before.iter().any(|b| name.starts_with(b)) || after.iter().any(|a| name.ends_with(a));
        if half {
            used.push(name.to_string());
        }
    }
    for name in used {
        let name = file.names.get(&name);
        file.ir.mentioned.insert(name);
    }
    for (word, _) in times.iter().filter(|(_, n)| **n > 0) {
        let name = file.names.get(word);
        file.ir.mentioned.insert(name);
    }
    file.name_params();
}

/// The lines of the function that starts on `line`: (first, last).
pub fn definition(source: &[u8], line: usize) -> Option<(usize, usize)> {
    let text = String::from_utf8_lossy(source);
    let tree = parse::parse(&text).ok()?;
    let mut todo: Vec<Node> = vec![tree.root()];
    while let Some(n) = todo.pop() {
        let (first, last) = (n.line() as usize, n.end_line() as usize);
        if first == line && matches!(n.kind(), Kind::Function | Kind::BatsTest | Kind::Command) {
            return Some((line, last));
        }
        if first <= line && last >= line {
            todo.extend(n.children());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_becomes_an_ir() {
        let script = "#!/bin/bash\nset -e\nrun() {\n  local x=$1\n  a | b || c\n}\nrun y\n";
        let ir = read("bin/run", script.as_bytes(), Want::ALL).text();
        let calls = ir.calls.iter().map(|c| (&c.owner[..], &c.name[..], c.line));
        assert_eq!(
            calls.collect::<Vec<_>>(),
            [
                ("bin/run", "set", 2),
                ("bin/run.run", "local", 4),
                ("bin/run.run", "a", 5),
                ("bin/run.run", "b", 5),
                ("bin/run.run", "c", 5),
                // `run` of Bats would run `y`; this one is the script's own.
                ("bin/run", "run", 7),
            ]
        );
        assert_eq!((ir.lines, ir.lang, ir.error), (7, "bash", None));
        assert_eq!(ir.catches.len(), 1);
    }

    #[test]
    fn a_script_for_another_shell_is_left_alone() {
        let other = read("a.sh", b"#!/bin/zsh\nfoo=(${(f)x}) () {\n", Want::ALL).text();
        assert_eq!((other.error, other.calls.len()), (None, 0));
        let broken = read("a.sh", b"if\n", Want::ALL).text();
        assert_eq!(broken.error.as_deref(), Some("SyntaxError: line 2"));
    }

    #[test]
    fn names_put_together_are_used() {
        let script = "do_a() { :; }\nb_done() { :; }\nc() { :; }\ndo_\"$1\"; \"${2}_done\"\n";
        let ir = read("x.sh", script.as_bytes(), Want::ALL).text();
        let used = ["do_a", "b_done", "c"].map(|n| ir.mentioned.contains(n));
        assert_eq!(used, [true, true, false]);
    }

    #[test]
    fn a_function_is_found_by_its_line() {
        let script = b"a\nf() {\n  b\n}\nc\n";
        assert_eq!(definition(script, 2), Some((2, 4)));
        assert_eq!(definition(script, 9), None);
    }
}
