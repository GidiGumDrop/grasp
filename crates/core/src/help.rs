//! What grasp says about how to use it.

use crate::commands::{COMMON, Command, GROUPS, HIDDEN, OPTIONS, commands};
use crate::style::Style;

pub fn is_command(name: &str) -> bool {
    HIDDEN.contains(&name) || commands().any(|c| c.name == name)
}

/// How an option can be spelled: `-v` and `--verbose` for `-v, --verbose`.
fn spelled(option: &'static str) -> impl Iterator<Item = &'static str> {
    let each = option.split(", ");
    each.map(|o| o.split(' ').next().unwrap_or(o))
}

fn flags() -> impl Iterator<Item = &'static str> {
    OPTIONS.iter().flat_map(|(o, _)| spelled(o))
}

pub fn is_option(typed: &str) -> bool {
    flags().any(|f| f == typed)
}

/// Whether command `name` takes an option. One that it would pass over is an error: whoever
/// gave it counts on what it does.
pub fn takes(name: &str, option: &str) -> bool {
    // Scripts written for an older grasp say which engine. That nothing saved is used can be
    // asked of any command, as most use nothing.
    let any = ["--engine NAME", "--no-cache", "--no-server"];
    let any = COMMON.iter().chain(&any);
    let own = commands()
        .filter(|c| c.name == name)
        .flat_map(|c| c.options);
    any.chain(own).any(|o| spelled(o).any(|f| f == option))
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
