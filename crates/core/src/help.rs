//! The commands, and what grasp says about how to use them.

use crate::style::Style;

pub struct Command {
    pub name: &'static str,
    /// What comes after the name.
    args: &'static str,
    summary: &'static str,
    /// What `grasp help NAME` adds.
    more: &'static str,
    options: &'static [&'static str],
}

/// An option: how it is written, and what it does.
const OPTIONS: [(&str, &str); 54] = [
    (
        "--base REV",
        "compare with REV (auto selects a Git merge base for check)",
    ),
    ("--errors-only", "leave warnings out"),
    (
        "-v, --verbose",
        "show every finding, why its rule exists, and undecided places",
    ),
    ("--format FORMAT", "text, json, sarif or gcc"),
    ("--json", "short for --format json"),
    ("--baseline FILE", "use this instead of .grasp/baseline.lp"),
    ("--baseline-mode MODE", "warn, error, ignore or ratchet"),
    ("--profile PROFILE", "fast, balanced or strict"),
    ("--facts FILE", "facts from another tool, as JSONL"),
    ("--scip FILE", "a .scip index"),
    (
        "--verify-rules",
        "fail if the rules are not those that grasp lock recorded",
    ),
    (
        "--rules-hash HEX",
        "fail if the rules do not have this hash",
    ),
    ("--max-memory-mb N", "fail above this much memory"),
    ("--no-cache", "use nothing that an earlier check saved"),
    ("--no-server", "do not ask a running grasp serve"),
    ("--path FILE", "only what concerns this file"),
    (
        "--compact",
        "rank concise guidance by relevance to the file",
    ),
    ("--budget N", "show up to N words of compact guidance"),
    ("--rule ID", "test only this rule and its fixtures"),
    ("--no-examples", "leave out example code"),
    ("--pack NAME", "add this pack of rules"),
    ("--list-packs", "name the packs there are"),
    ("--rev REV", "a branch, tag or commit"),
    ("--dir DIR", "the pack's directory in the repository"),
    (
        "--catalog FILE",
        "use this list of packs instead of grasp's",
    ),
    (
        "--sha256 HEX",
        "fail if the pack does not have this checksum",
    ),
    ("--force", "give up changes made here to a pack's files"),
    ("--no-baseline", "do not accept what is found today"),
    ("--commits N", "how many commits to look at"),
    ("--history", "learn from what past commits corrected"),
    (
        "--accept RULE",
        "write this suggested rule and its examples, or all",
    ),
    ("--out FILE", "write here"),
    ("--rules DIR", "use this instead of the nearest .grasp/"),
    ("--color WHEN", "auto, always or never"),
    ("--limit N", "show this many"),
    (
        "--trace",
        "show the facts and statements that each finding follows from",
    ),
    ("--dry-run", "show what would be written, and write nothing"),
    (
        "--template NAME",
        "restricted-call, restricted-import, naming or required-decorator",
    ),
    ("--why TEXT", "why the rule matters"),
    (
        "--target NAME",
        "the function, package or decorator; can be repeated",
    ),
    (
        "--allow MODULE",
        "leave out this module and what is inside it; can be repeated",
    ),
    (
        "--within MODULE",
        "look only at this module and what is inside it; can be repeated",
    ),
    (
        "--kind KIND",
        "class, function, method, struct, enum or interface",
    ),
    (
        "--inherits NAME",
        "only what inherits from this class or trait",
    ),
    (
        "--ends-with WORD",
        "the last word of the names; can be repeated",
    ),
    ("--lang LANGUAGE", "python, rust, typescript, go or bash"),
    ("--id ID", "the rule's id"),
    ("--title TEXT", "the rule in one sentence"),
    ("--fix TEXT", "what to do about a finding"),
    ("--severity LEVEL", "error or warn"),
    ("--applies GLOB", "the files that grasp spec shows it for"),
    ("--engine NAME", ""),
    ("-h, --help", "show help for a command"),
    ("-V, --version", "show the version"),
];

/// What every command takes.
const COMMON: [&str; 3] = ["--rules DIR", "--color WHEN", "-h, --help"];

const fn command(
    name: &'static str,
    args: &'static str,
    summary: &'static str,
    more: &'static str,
    options: &'static [&'static str],
) -> Command {
    Command {
        name,
        args,
        summary,
        more,
        options,
    }
}

const START: [Command; 6] = [
    command(
        "scan",
        "[root]",
        "preview conventions and findings without changing the repository",
        "Tries the default packs in temporary storage. Use --commits 0 to skip history.",
        &["--commits N", "--pack NAME"],
    ),
    command(
        "init",
        "[root]",
        "make rules for this codebase from what it does already",
        "Installs the rules that fit, learns the conventions the code follows, accepts what breaks\na rule today, and shows what the rules would have caught in the last commits.",
        &["--pack NAME", "--list-packs", "--no-baseline"],
    ),
    command(
        "connect",
        "[claude] [git] [github] [agents]",
        "have your coding agent, git and CI run grasp",
        "Without a name it shows what is connected and changes nothing.",
        &[],
    ),
    command(
        "history",
        "[root]",
        "show what the rules would have caught in past commits",
        "",
        &["--commits N"],
    ),
    command(
        "pack",
        "[search [word]] [add PACK] [list] [update [name]]",
        "find, add and update rules that others wrote",
        "PACK is a name that search shows, a directory such as ./rules, or a Git address. What is\nadded is pinned to a commit and checksums in .grasp/packs.lock.json. No code in it is run,\nand an update keeps what you changed or stops.",
        &[
            "--rev REV",
            "--dir DIR",
            "--catalog FILE",
            "--sha256 HEX",
            "--force",
        ],
    ),
    command(
        "learn",
        "--history [root]",
        "suggest rules from what past commits kept correcting",
        "Looks for calls, imports and missing arguments that commits corrected again and again, runs\na rule for each on that history, and shows those that hold up. Writes nothing without --accept.",
        &["--history", "--commits N", "--accept RULE"],
    ),
];

const DAILY: [Command; 4] = [
    command(
        "check",
        "[root]",
        "check the code",
        "Ends with 0 when it passed, 1 when a rule is broken, 2 when the rules or the options are\ninvalid, and 3 when something could not be decided.",
        &[
            "--base REV",
            "--errors-only",
            "-v, --verbose",
            "--format FORMAT",
            "--baseline FILE",
            "--baseline-mode MODE",
            "--profile PROFILE",
            "--facts FILE",
            "--scip FILE",
            "--verify-rules",
            "--rules-hash HEX",
            "--max-memory-mb N",
            "--no-cache",
            "--no-server",
        ],
    ),
    command(
        "spec",
        "[root]",
        "show the rules for a file before you edit it",
        "",
        &["--path FILE", "--no-examples", "--compact", "--budget N"],
    ),
    command(
        "rules",
        "[root]",
        "list the rules and what each one finds",
        "",
        &["--base REV"],
    ),
    command(
        "baseline",
        "[root]",
        "accept today's findings, so that only new ones fail",
        "",
        &["--baseline FILE", "--facts FILE", "--scip FILE"],
    ),
];

const WRITING: [Command; 7] = [
    command(
        "rule",
        "new [root]",
        "write a rule from a template, with examples that prove it",
        "Asks for what the options do not say when it runs at a terminal. A script has to say\n--template, --why and what the template needs:\n  restricted-call, restricted-import   --target\n  naming                               --kind, --ends-with, and --within or --inherits\n  required-decorator                   --kind, --target, and --within or --inherits\nNothing is written unless the rule flags its bad example and passes its good one.",
        &[
            "--template NAME",
            "--why TEXT",
            "--target NAME",
            "--allow MODULE",
            "--within MODULE",
            "--kind KIND",
            "--inherits NAME",
            "--ends-with WORD",
            "--lang LANGUAGE",
            "--id ID",
            "--title TEXT",
            "--fix TEXT",
            "--severity LEVEL",
            "--applies GLOB",
            "--dry-run",
        ],
    ),
    command(
        "query",
        "['QUESTION'] [root]",
        "ask what the body of a rule would match in this code",
        "Such as grasp query 'call(At, F, _, \"eval\"), def(F, function, M, _)'. What the rules\nconclude can be asked for too. Without a question it reads one from each line of input.",
        &[
            "--path FILE",
            "--limit N",
            "--json",
            "--base REV",
            "--facts FILE",
            "--scip FILE",
        ],
    ),
    command(
        "facts",
        "[name]",
        "show what a rule can ask about, or what grasp sees in a file",
        "With --path it prints the facts of that file, all or only those called NAME.",
        &["--path FILE"],
    ),
    command(
        "test",
        "[root]",
        "check every rule against its good and bad examples",
        "",
        &["-v, --verbose", "--rule ID"],
    ),
    command(
        "explain",
        "[rule]",
        "show one rule: its text, its reason, and what it finds",
        "Without a rule it shows how all of them are evaluated. With --trace it shows how each\nfinding came about, or where the rule stops matching when it finds nothing.",
        &[
            "--trace",
            "--limit N",
            "--path FILE",
            "--base REV",
            "--facts FILE",
            "--scip FILE",
        ],
    ),
    command(
        "lint",
        "[root]",
        "check that the rules are valid",
        "",
        &["-v, --verbose"],
    ),
    command(
        "lock",
        "[root]",
        "record a hash of the rules, to notice changes to them",
        "",
        &[],
    ),
];

const OTHER: [Command; 4] = [
    command(
        "osv",
        "FILE",
        "turn an OSV, cargo, pip or npm audit report into facts",
        "",
        &["--out FILE"],
    ),
    command(
        "scip",
        "FILE",
        "turn a .scip index into facts",
        "",
        &["--out FILE"],
    ),
    command(
        "mcp",
        "[root]",
        "offer spec, check and test to an agent over MCP",
        "",
        &[],
    ),
    command(
        "serve",
        "[root]",
        "keep a codebase in memory, to answer faster at the cost of memory",
        "",
        &[],
    ),
];

const GROUPS: [(&str, &[Command]); 4] = [
    ("Start", &START),
    ("Every day", &DAILY),
    ("Writing rules", &WRITING),
    ("Other tools", &OTHER),
];

/// Commands that are for hooks, not for people.
const HIDDEN: [&str; 1] = ["hook"];

pub fn commands() -> impl Iterator<Item = &'static Command> {
    GROUPS.iter().flat_map(|(_, commands)| commands.iter())
}

pub fn is_command(name: &str) -> bool {
    HIDDEN.contains(&name) || commands().any(|c| c.name == name)
}

/// The options themselves: `--verbose` of `-v, --verbose`.
fn flags() -> impl Iterator<Item = &'static str> {
    let spelled = OPTIONS.iter().flat_map(|(o, _)| o.split(", "));
    spelled.map(|o| o.split(' ').next().unwrap_or(o))
}

/// How many letters have to change for `a` to become `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, c) in a.chars().enumerate() {
        let mut above = row[0];
        row[0] = i + 1;
        for (j, d) in b.iter().enumerate() {
            let change = above + usize::from(c != *d);
            above = row[j + 1];
            row[j + 1] = change.min(above + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// `. Did you mean X?` when one of `names` is close to `typed`.
fn meant(typed: &str, names: impl Iterator<Item = &'static str>) -> String {
    let near = names.map(|n| (distance(typed, n), n)).min();
    match near.filter(|(d, _)| *d <= 2 && *d * 2 < typed.len()) {
        Some((_, name)) => format!(". Did you mean {name}?"),
        None => String::new(),
    }
}

pub fn unknown_command(typed: &str) -> String {
    let hint = meant(typed, commands().map(|c| c.name));
    format!("there is no command `{typed}`{hint}")
}

pub fn unknown_option(typed: &str) -> String {
    format!("there is no option `{typed}`{}", meant(typed, flags()))
}

/// What `grasp --help` prints, or `grasp help NAME`.
pub fn help(name: Option<&str>, s: Style) -> String {
    match name.and_then(|n| commands().find(|c| c.name == n)) {
        Some(c) => about(c, s),
        None => overview(s),
    }
}

fn overview(s: Style) -> String {
    let mut out = String::from("grasp checks code against the rules in .grasp/\n\n");
    out += &format!("{} grasp COMMAND [options]\n", s.bold("Usage:"));
    for (title, commands) in GROUPS {
        out += &format!("\n{}\n", s.bold(title));
        for c in commands {
            out += &format!("  {}{}\n", s.place(&format!("{:<10}", c.name)), c.summary);
        }
    }
    out + "\ngrasp help COMMAND shows its options."
}

fn about(c: &Command, s: Style) -> String {
    let usage = format!("grasp {} [options] {}", c.name, c.args);
    let first = c
        .summary
        .chars()
        .next()
        .map(|f| f.to_uppercase().to_string());
    let summary = first.unwrap_or_default() + &c.summary[1..];
    let mut out = format!("{summary}.\n\n{} {usage}\n", s.bold("Usage:"));
    if !c.more.is_empty() {
        out += &format!("\n{}\n", c.more);
    }
    out += &format!("\n{}\n", s.bold("Options"));
    for option in c.options.iter().chain(&COMMON) {
        let does = OPTIONS.iter().find(|(o, _)| o == option);
        let does = does.map_or("", |(_, does)| does);
        out += &format!("  {}{does}\n", s.place(&format!("{option:<22}")));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_of_a_command_is_described() {
        for c in commands() {
            for o in c.options {
                assert!(
                    OPTIONS.iter().any(|(p, does)| p == o && !does.is_empty()),
                    "{o}"
                );
            }
        }
    }

    #[test]
    fn a_slip_gets_a_suggestion() {
        assert!(unknown_command("chekc").ends_with("Did you mean check?"));
        assert!(unknown_option("--errors-olny").ends_with("Did you mean --errors-only?"));
        assert_eq!(unknown_command("deploy"), "there is no command `deploy`");
    }
}
