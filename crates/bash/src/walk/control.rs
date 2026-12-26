//! What runs in which order, and who sees whether it failed.

use super::Walk;
use super::*;

impl Walk<'_> {
    /// Reads commands one after another; `last` says who sees how the last one ended. Gives the
    /// calls among them.
    pub(super) fn list(&mut self, n: Node, last: Status) -> Vec<Site> {
        let mut out = vec![];
        let is_command = |c: &Node| c.kind() != Kind::Heredoc;
        for body in n.children().filter(|c| !is_command(c)) {
            self.expansions(body);
        }
        let mut commands = n.children().filter(is_command).peekable();
        while let Some(c) = commands.next() {
            let status = match commands.peek() {
                None => last,
                Some(next) if next.text().contains("$?") => Status::Used,
                Some(_) if last == Status::Lost => Status::Lost,
                Some(_) => Status::Unused,
            };
            out.extend(self.command(c, status));
        }
        out
    }

    pub(super) fn command(&mut self, n: Node, status: Status) -> Vec<Site> {
        grasp_syntax::deep(|| self.any_command(n, status))
    }

    fn any_command(&mut self, n: Node, status: Status) -> Vec<Site> {
        match n.kind() {
            Kind::Command => self.simple(n, status),
            Kind::List | Kind::Group | Kind::Subshell => self.list(n, status),
            Kind::Pipeline => self.pipeline(n, status),
            Kind::And => self.both(n, status),
            Kind::Or => self.either(n, status),
            Kind::Not => self.children(n, Status::Used),
            Kind::Background => self.children(n, Status::Used),
            Kind::If => self.if_command(n, status),
            Kind::Loop | Kind::For => self.loop_command(n),
            Kind::Case => self.case(n, status),
            Kind::Function | Kind::BatsTest => {
                self.define_function(n);
                vec![]
            }
            Kind::Bracket | Kind::Arithmetic => self.test_command(n, status),
            Kind::Heredoc => {
                self.expansions(n);
                vec![]
            }
            // A command with redirections around it.
            Kind::Other => self.children(n, status),
            _ => {
                self.expansions(n);
                vec![]
            }
        }
    }

    fn children(&mut self, n: Node, status: Status) -> Vec<Site> {
        n.children().flat_map(|c| self.command(c, status)).collect()
    }

    fn pipeline(&mut self, n: Node, status: Status) -> Vec<Site> {
        let steps: Vec<Node> = n.children().filter(|c| c.kind() != Kind::Heredoc).collect();
        let mut out: Vec<Site> = vec![];
        for (i, step) in steps.iter().enumerate() {
            let how = match i + 1 == steps.len() || self.pipefail {
                true => status,
                false => Status::Lost,
            };
            let calls = self.command(*step, how);
            for &to in &calls {
                self.ir.chains.extend(out.iter().map(|&from| (to, from)));
                if self.want.has(Want::FLOW) {
                    for &from in &out {
                        self.ir.flows.push(Flow {
                            from: format!("result({})", self.at(from)),
                            to: format!("input({},\"stdin\")", self.at(to)),
                            kind: "copy",
                        });
                    }
                }
            }
            out = calls;
        }
        for body in n.children().filter(|c| c.kind() == Kind::Heredoc) {
            self.expansions(body);
        }
        out
    }

    /// Reads what may run or not, or several times: after a `shift` in it nobody can say which
    /// argument is which.
    fn perhaps(&mut self, n: Node, status: Status) -> Vec<Site> {
        let shifted = self.function.shifted;
        let out = self.command(n, status);
        if self.function.shifted != shifted {
            self.function.shifted = None;
        }
        out
    }

    fn both(&mut self, n: Node, status: Status) -> Vec<Site> {
        let last = n.last();
        let each = n.children().flat_map(|c| match Some(c) == last {
            true => self.perhaps(c, status),
            false => self.command(c, Status::Used),
        });
        each.collect()
    }

    fn either(&mut self, n: Node, status: Status) -> Vec<Site> {
        if let (Some(tried), Some(other)) = (n.first(), n.last()) {
            self.handler(n, tried, other, n);
        }
        self.both(n, status)
    }

    fn if_command(&mut self, n: Node, status: Status) -> Vec<Site> {
        let mut out = vec![];
        for part in n.children() {
            out.extend(match part.is(Field::Condition) {
                true => self.command(part, Status::Used),
                false => self.perhaps(part, status),
            });
        }
        if let Some(condition) = n.get(Field::Condition).and_then(Node::last) {
            let failed = match condition.kind() {
                Kind::Not => n.get(Field::Body),
                _ => n.get(Field::Alternative),
            };
            if let Some(body) = failed.filter(|b| b.kind() == Kind::List) {
                self.handler(n, condition, body, body);
            }
        }
        out
    }

    fn loop_command(&mut self, n: Node) -> Vec<Site> {
        if let Some(name) = n.get(Field::Name) {
            self.bind_loop(n, name);
        }
        let mut out = vec![];
        for part in n.children() {
            // How each round but the last ended, nobody asks.
            let how = match part.is(Field::Condition) {
                true => Status::Used,
                false => Status::Unused,
            };
            out.extend(self.perhaps(part, how));
        }
        out
    }

    fn case(&mut self, n: Node, status: Status) -> Vec<Site> {
        let mut out = vec![];
        for part in n.children() {
            if part.kind() != Kind::CaseItem {
                self.expansions(part);
                continue;
            }
            for c in part.children() {
                out.extend(self.perhaps(c, status));
            }
        }
        out
    }
}
