//! What CPython rejects and tree-sitter's grammar accepts, so a file parses in both or neither.

use tree_sitter::{Node, Tree};

/// Nesting deeper than this is an error in the parser.
pub const MAX_DEPTH: usize = 200;
/// CPython's tokenizer refuses the 201st open bracket.
const MAX_BRACKETS: usize = 200;
/// tree-sitter nodes nest a few times deeper than `ast` nodes; past this, `ast` nesting is
/// past MAX_DEPTH too, and the tree is not lowered at all.
const MAX_TREE_DEPTH: usize = 4 * MAX_DEPTH + MAX_BRACKETS;

fn line(n: Node) -> usize {
    n.start_position().row + 1
}

/// The kinds that start a logical line: statements, and the clauses of compound statements.
fn starts_line(n: Node, parent: &str) -> bool {
    match Some(parent) {
        Some("module" | "block") => true,
        Some("decorated_definition") => true,
        _ => matches!(
            n.kind(),
            "elif_clause"
                | "else_clause"
                | "except_clause"
                | "except_group_clause"
                | "finally_clause"
                | "case_clause"
        ),
    }
}

pub fn source(tree: &Tree, src: &[u8]) -> Result<(), String> {
    let mut brackets = 0usize;
    let mut lines = vec![];
    // In document order, with a cursor: the kinds of the nodes above are kept in `above`
    // (Node::parent searches from the root).
    let mut cursor = tree.walk();
    let mut above: Vec<&str> = vec![""];
    loop {
        let n = cursor.node();
        let (depth, parent) = (above.len(), *above.last().expect("never empty"));
        if depth > MAX_TREE_DEPTH {
            return Err(format!(
                "RecursionError: line {}: nested too deeply",
                line(n)
            ));
        }
        match n.kind() {
            "(" | "[" | "{" if !n.is_named() => {
                brackets += 1;
                if brackets > MAX_BRACKETS {
                    return Err(format!(
                        "SyntaxError: line {}: too many nested parentheses",
                        line(n)
                    ));
                }
            }
            ")" | "]" | "}" if !n.is_named() => brackets = brackets.saturating_sub(1),
            // tree-sitter takes `if x:` with nothing indented after it for an empty block.
            "block" if n.named_child_count() == 0 => {
                return Err(format!(
                    "IndentationError: line {}: expected an indented block",
                    line(n)
                ));
            }
            "expression_statement"
                if n.named_child(0)
                    .is_some_and(|c| c.kind() == "named_expression") =>
            {
                return Err(format!(
                    "SyntaxError: line {}: `:=` is no statement",
                    line(n)
                ));
            }
            // `{**rest}` comes once, and last.
            "dict_pattern" => {
                let mut c = n.walk();
                let kinds: Vec<&str> = n
                    .named_children(&mut c)
                    .map(|k| k.kind())
                    .filter(|k| !matches!(*k, "comment" | "line_continuation"))
                    .collect();
                let splats = kinds.iter().filter(|k| **k == "splat_pattern").count();
                if splats > 1 || (splats == 1 && kinds.last() != Some(&"splat_pattern")) {
                    return Err(format!(
                        "SyntaxError: line {}: `**rest` must come once, last",
                        line(n)
                    ));
                }
            }
            _ => {}
        }
        if n.is_named()
            && !matches!(n.kind(), "comment" | "line_continuation")
            && starts_line(n, parent)
        {
            lines.push((n.start_position(), parent == "module"));
        }
        if cursor.goto_first_child() {
            above.push(n.kind());
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return tabs(src, lines);
            }
            above.pop();
        }
    }
}

/// CPython's TabError: indentation measured with tabs of 8 columns and of 1 must order the
/// logical lines the same way.
/// A module's statements start at column 0 (the grammar allows them indented).
fn tabs(src: &[u8], mut starts: Vec<(tree_sitter::Point, bool)>) -> Result<(), String> {
    starts.sort_by_key(|(p, _)| p.row);
    starts.dedup_by_key(|(p, _)| p.row);
    let mut line_starts = vec![0];
    line_starts.extend(
        src.iter()
            .enumerate()
            .filter(|(_, c)| **c == b'\n')
            .map(|(i, _)| i + 1),
    );
    let mut stack = vec![(0usize, 0usize)];
    for (p, top) in starts {
        let Some(&from) = line_starts.get(p.row) else {
            continue;
        };
        let lead = &src[from..from + p.column];
        // Only lines whose statement is the first thing on them.
        if !lead.iter().all(|c| matches!(c, b' ' | b'\t' | b'\x0c')) {
            continue;
        }
        let (mut col, mut alt) = (0, 0);
        for &c in lead {
            match c {
                b' ' => (col, alt) = (col + 1, alt + 1),
                b'\t' => (col, alt) = ((col / 8 + 1) * 8, alt + 1),
                _ => (col, alt) = (0, 0),
            }
        }
        if top && col != 0 {
            return Err(format!(
                "IndentationError: line {}: unexpected indent",
                p.row + 1
            ));
        }
        let tab_error = || {
            Err(format!(
                "TabError: line {}: inconsistent use of tabs and spaces",
                p.row + 1
            ))
        };
        let &(top, alt_top) = stack.last().expect("never empty");
        if col == top {
            if alt != alt_top {
                return tab_error();
            }
        } else if col > top {
            if alt <= alt_top {
                return tab_error();
            }
            stack.push((col, alt));
        } else {
            while stack.len() > 1 && col < stack.last().expect("never empty").0 {
                stack.pop();
            }
            let &(top, alt_top) = stack.last().expect("never empty");
            if col != top {
                return Err(format!(
                    "IndentationError: line {}: unindent does not match",
                    p.row + 1
                ));
            }
            if alt != alt_top {
                return tab_error();
            }
        }
    }
    Ok(())
}

/// How deeply statements and expressions nest.
pub fn depth(body: &[crate::ast::Stmt]) -> usize {
    use crate::ast::Node;
    let mut todo: Vec<(Node, usize)> = body.iter().map(|s| (Node::Stmt(s), 0)).collect();
    let mut best = 0;
    while let Some((n, mut d)) = todo.pop() {
        if matches!(n, Node::Stmt(_) | Node::Expr(_)) {
            d += 1;
        }
        best = best.max(d);
        todo.extend(n.children().into_iter().map(|c| (c, d)));
    }
    best
}
