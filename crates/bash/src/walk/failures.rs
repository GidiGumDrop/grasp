//! What happens when a command fails.

use super::Walk;
use super::*;

/// What runs when something failed.
#[derive(Clone, Copy, PartialEq)]
enum Reaction {
    Nothing,
    /// The function or the script ends with it.
    Leaves,
    Something,
}

/// The words of a simple command.
pub(super) fn words(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    n.children().filter(|w| w.kind() == Kind::Word)
}

fn reaction(n: Node) -> Reaction {
    match n.kind() {
        Kind::Command => {
            let mut words = words(n).map(Node::text);
            match (words.next(), words.next()) {
                (Some("true" | ":"), _) => Reaction::Nothing,
                (Some("return" | "exit"), Some("0")) => Reaction::Something,
                (Some("return" | "exit"), _) => Reaction::Leaves,
                _ => Reaction::Something,
            }
        }
        Kind::List | Kind::Group | Kind::Subshell | Kind::Other => {
            let mut all = n.children().filter(|c| c.kind() != Kind::Heredoc);
            let first = all.next().map_or(Reaction::Nothing, reaction);
            match all.last() {
                None => first,
                Some(last) if reaction(last) == Reaction::Leaves => Reaction::Leaves,
                Some(_) => Reaction::Something,
            }
        }
        _ => Reaction::Something,
    }
}

/// Whether what decides how `n` ends is only a test, which says no rather than fail.
fn is_question(n: Node) -> bool {
    match n.kind() {
        Kind::Bracket | Kind::Arithmetic => true,
        Kind::Command => words(n)
            .next()
            .is_none_or(|w| matches!(w.text(), "[" | "test")),
        Kind::Not | Kind::And | Kind::Or | Kind::Other | Kind::Pipeline => {
            n.children().all(is_question)
        }
        _ => false,
    }
}

impl Walk<'_> {
    /// Notes that `other` runs when `tried` fails. `whole` is what a comment about it stands in
    /// or after.
    pub(super) fn handler(&mut self, n: Node, tried: Node, other: Node, whole: Node) {
        if is_question(tried) {
            return;
        }
        let how = match reaction(other) {
            Reaction::Nothing if whole.is_explained() => "explained",
            Reaction::Nothing => "swallows",
            Reaction::Leaves => "reraises",
            Reaction::Something => "handles",
        };
        if self.want.has(Want::CATCHES) {
            self.ir.catches.push(Catch {
                owner: self.owner,
                line: n.line(),
                expr: Expr::Unknown,
                scope: self.owner,
                how,
            });
        }
        if how == "reraises" && self.want.has(Want::PROPAGATES) {
            self.ir.propagates.push((self.owner, other.line()));
        }
    }

    /// Notes that nothing sees whether the call at `site` failed, if nothing does.
    pub(super) fn unseen(&mut self, site: Site, status: Status) {
        let unseen = match status {
            Status::Used => false,
            Status::Unused => !self.errexit,
            Status::Lost => true,
        };
        if unseen && self.want.has(Want::DISCARDED) {
            self.ir.discarded.push(site);
        }
    }
}
