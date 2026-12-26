//! Where a path in a script leads, when that can be told without running it: scripts find the
//! others next to them by way of `$0`, `$BASH_SOURCE` and `dirname`.

use crate::parse::{Kind, Node};
use crate::words::literal;
use grasp_syntax::tree::Field;
use std::collections::BTreeMap;

/// What a path starts from.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// This path of the repository.
    Known(String),
    /// Some directory, and this below it.
    Below(String),
    /// Wherever the script is run from.
    Relative(String),
}

pub struct Places {
    /// The script's own path.
    script: String,
    /// Variables that hold a known path.
    known: BTreeMap<String, String>,
}

/// `path` without `.` and `..`, unless it leads out of the repository.
pub fn normal(path: &str) -> Option<String> {
    let mut out: Vec<&str> = vec![];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(out.pop()?),
            part => out.push(part),
        }
    }
    Some(out.join("/"))
}

fn parent(path: &str) -> String {
    path.rsplit_once('/').map_or("", |(dir, _)| dir).to_string()
}

impl Places {
    pub fn new(script: &str) -> Places {
        Places {
            script: script.to_string(),
            known: BTreeMap::new(),
        }
    }

    /// `path` as one that is next to the script.
    pub fn beside(&self, path: &str) -> Option<String> {
        normal(&format!("{}/{path}", parent(&self.script)))
    }

    /// Notes what a variable is set to.
    pub fn set(&mut self, name: &str, value: Option<Node>) {
        match value.and_then(|v| self.of(v)) {
            Some(Place::Known(path)) => drop(self.known.insert(name.into(), path)),
            _ => drop(self.known.remove(name)),
        }
    }

    pub fn of(&self, n: Node) -> Option<Place> {
        if let Some(text) = literal(n) {
            return Some(Place::Relative(text));
        }
        match n.kind() {
            Kind::Variable => Some(self.variable(n)),
            Kind::Substitution => Some(
                self.printed(n)
                    .map_or(Place::Below(String::new()), Place::Known),
            ),
            Kind::Word | Kind::Double => {
                let mut parts = n.children();
                let first = self.of(parts.next()?)?;
                let rest: String = parts.map(literal).collect::<Option<_>>()?;
                match first {
                    Place::Known(p) => normal(&(p + &rest)).map(Place::Known),
                    Place::Below(p) => Some(Place::Below(p + &rest)),
                    Place::Relative(p) => Some(Place::Relative(p + &rest)),
                }
            }
            _ => None,
        }
    }

    fn variable(&self, n: Node) -> Place {
        let unknown = Place::Below(String::new());
        let name = n.get(Field::Name).map_or("", Node::text);
        let path = match name {
            "0" | "BASH_SOURCE" => Some(&self.script),
            _ => self.known.get(name),
        };
        let Some(path) = path.filter(|_| n.first().is_some_and(|p| p.is(Field::Name))) else {
            return unknown;
        };
        let op = n.get(Field::Function).map(Node::text);
        match (op, n.get(Field::Value).map(Node::text)) {
            (None, _) => Place::Known(path.clone()),
            (Some("%"), Some("/*")) => Place::Known(parent(path)),
            // `${BASH_SOURCE[0]:-$0}`
            (Some(":-" | "-"), _) => Place::Known(path.clone()),
            _ => unknown,
        }
    }

    /// The path that the commands in `$(..)` print.
    fn printed(&self, n: Node) -> Option<String> {
        let mut commands = vec![];
        simple_commands(n, &mut commands);
        let (mut here, mut out) = (None, None);
        for c in commands {
            let words: Vec<Node> = c.children().filter(|w| w.kind() == Kind::Word).collect();
            let name = words.first().map_or("", |w| w.text());
            let options = |w: &Node| w.text().starts_with('-');
            let operand = words.iter().skip(1).find(|w| !options(w));
            let path = || match self.of(*operand?)? {
                Place::Known(p) => Some(p),
                _ => None,
            };
            match name {
                "cd" => here = Some(path()?),
                "pwd" => out = here.clone(),
                "dirname" => out = path().map(|p| parent(&p)),
                "readlink" | "realpath" | "greadlink" => out = path(),
                "git" if c.text().contains("--show-toplevel") => out = Some(String::new()),
                _ => return None,
            }
        }
        out
    }
}

fn simple_commands<'t>(n: Node<'t>, out: &mut Vec<Node<'t>>) {
    for c in n.children() {
        match c.kind() {
            Kind::Command => out.push(c),
            Kind::List | Kind::And | Kind::Other => simple_commands(c, out),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    /// Where the word leads that `cmd` is given at the end of `script`.
    fn leads(script: &str) -> Option<Place> {
        let mut places = Places::new("bin/tools/run");
        let tree = parse(script).ok()?;
        for c in tree.root().children() {
            let first = c.first()?;
            if first.kind() == Kind::Assign {
                let name = first.get(Field::Name).map_or("", Node::text);
                places.set(name, first.get(Field::Value));
            }
        }
        places.of(tree.root().last()?.last()?)
    }

    #[test]
    fn a_script_finds_what_is_next_to_it() {
        for (script, want) in [
            (". \"$(dirname \"$0\")/lib.sh\"", "bin/tools/lib.sh"),
            (". \"${BASH_SOURCE[0]%/*}/../lib.sh\"", "bin/lib.sh"),
            (
                "D=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\n. \"$D/lib.sh\"",
                "bin/tools/lib.sh",
            ),
            (
                "ROOT=$(git rev-parse --show-toplevel)\nL=$ROOT/lib\n. $L/a.sh",
                "lib/a.sh",
            ),
            (
                "D=$(dirname -- \"$(readlink -f \"$0\")\")\n. \"$D\"/a.sh",
                "bin/tools/a.sh",
            ),
        ] {
            let want = Some(Place::Known(want.into()));
            assert_eq!(leads(script), want, "{script}");
        }
    }

    #[test]
    fn what_cannot_be_told_is_not_guessed() {
        let below = Some(Place::Below("/a.sh".into()));
        assert_eq!(leads(". \"$HOME/a.sh\""), below);
        assert_eq!(leads("D=$(dirname \"$0\")\nD=$1\n. $D/a.sh"), below);
        assert_eq!(
            leads(". lib/a.sh"),
            Some(Place::Relative("lib/a.sh".into()))
        );
        assert_eq!(leads(". \"$(dirname \"$0\")/$1\""), None);
        assert_eq!(normal("a/../../b"), None);
    }
}
