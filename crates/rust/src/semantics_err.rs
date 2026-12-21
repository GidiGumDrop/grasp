//! Error match-arm classification for Rust semantic extraction.

use tree_sitter::Node;

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

pub(super) fn is_err_pattern(p: Node, src: &[u8]) -> bool {
    match p.kind() {
        "match_pattern" | "parenthesized_pattern" => p
            .named_child(0)
            .is_some_and(|inner| is_err_pattern(inner, src)),
        "or_pattern" => {
            let mut c = p.walk();
            p.named_children(&mut c).any(|k| is_err_pattern(k, src))
        }
        "tuple_struct_pattern" => p.child_by_field_name("type").is_some_and(|t| {
            let s = text(t, src);
            s == "Err" || s.ends_with("::Err")
        }),
        _ => false,
    }
}

pub(super) fn err_arm_how(v: Node, src: &[u8]) -> &'static str {
    let is_empty_block = v.kind() == "block" && {
        let mut c = v.walk();
        !v.named_children(&mut c)
            .any(|k| !matches!(k.kind(), "line_comment" | "block_comment"))
    };
    if is_empty_block || v.kind() == "unit_expression" {
        "swallows"
    } else if has_err_reraise(v, src) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_err_reraise(n: Node, src: &[u8]) -> bool {
    if n.kind() == "return_expression" && text(n, src).contains("Err") {
        return true;
    }
    if n.kind() == "macro_invocation"
        && n.child_by_field_name("macro")
            .is_some_and(|m| text(m, src) == "panic")
    {
        return true;
    }
    if matches!(
        n.kind(),
        "line_comment"
            | "block_comment"
            | "string_literal"
            | "raw_string_literal"
            | "closure_expression"
    ) {
        return false;
    }
    let mut c = n.walk();
    n.named_children(&mut c).any(|k| has_err_reraise(k, src))
}
