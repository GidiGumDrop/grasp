//! String literals and f-strings, decoded into constants and formatted values.

use super::*;

impl<'s> Lower<'s> {
    /// A string literal, or several written side by side: one constant or one f-string.
    pub(super) fn string(&self, n: Node) -> Res<Expr> {
        let parts = match n.kind() {
            "concatenated_string" => named(n),
            _ => vec![n],
        };
        let parts_len = parts.len();
        let (mut pieces, mut f, mut bytes, mut text) = (vec![], false, false, false);
        let mut templates = 0;
        for s in parts {
            let prefix = self.string_part(s, &mut pieces)?;
            f |= prefix.f;
            templates += usize::from(prefix.t);
            bytes |= prefix.bytes;
            text |= !prefix.bytes;
        }
        if bytes && text {
            return Err("bytes and text literals side by side".into());
        }
        if templates > 0 && templates < parts_len {
            return Err("template strings and other literals side by side".into());
        }
        let kind = if templates > 0 {
            E::TemplateStr(self.joined(pieces, self.pos(n)))
        } else if f {
            E::JoinedStr(self.joined(pieces, self.pos(n)))
        } else {
            let mut s = PyStr::new();
            for p in &pieces {
                if let Piece::Text(t) = p {
                    s.push_py(t);
                }
            }
            E::Constant(if bytes {
                Const::Bytes(s.codes().map(|c| c as u8).collect())
            } else {
                Const::Str(s)
            })
        };
        Ok(Expr {
            kind,
            pos: self.pos(n),
        })
    }

    /// One literal of several side by side: its text and interpolations go to `pieces`.
    fn string_part(&self, s: Node, pieces: &mut Vec<Piece>) -> Res<Prefix> {
        let cs = all(s);
        let start = cs
            .first()
            .filter(|c| c.kind() == "string_start")
            .ok_or("string without a start")?;
        let prefix = Prefix::parse(self.text(*start))?;
        if prefix.bytes && !self.text(s).is_ascii() {
            return Err(format!(
                "line {}: bytes can only hold ASCII characters",
                s.start_position().row + 1
            ));
        }
        // The text between the quotes and around interpolations, however tree-sitter
        // splits it (a raw string of escapes alone has no `string_content`).
        let end = cs
            .iter()
            .rfind(|c| c.kind() == "string_end")
            .ok_or("string without an end")?;
        let mut at = start.end_byte();
        for c in cs.iter().filter(|c| c.kind() == "interpolation") {
            pieces.push(Piece::Text(strings::decode(
                self.at(at, c.start_byte()),
                prefix,
            )?));
            self.interpolation(*c, pieces)?;
            at = c.end_byte();
        }
        // The closing quote is as long as the opening one; tree-sitter puts the backslashes
        // that end a raw string into `string_end` too.
        let open = self.text(*start);
        let quote = open.len() - open.trim_end_matches(['"', '\'']).len();
        let close = end.end_byte().saturating_sub(quote).max(at);
        pieces.push(Piece::Text(strings::decode(self.at(at, close), prefix)?));
        Ok(prefix)
    }

    pub(super) fn joined(&self, pieces: Vec<Piece>, p: Pos) -> Vec<Expr> {
        let mut out = vec![];
        let mut text = PyStr::new();
        let flush = |text: &mut PyStr, out: &mut Vec<Expr>| {
            if !text.is_empty() {
                out.push(Expr {
                    kind: E::Constant(Const::Str(std::mem::take(text))),
                    pos: p,
                });
            }
        };
        for piece in pieces {
            match piece {
                Piece::Text(t) => text.push_py(&t),
                Piece::Value(v) => {
                    flush(&mut text, &mut out);
                    out.push(v);
                }
            }
        }
        flush(&mut text, &mut out);
        out
    }

    pub(super) fn interpolation(&self, n: Node, out: &mut Vec<Piece>) -> Res<()> {
        let value = self.expr(req(n, "expression")?)?;
        let conv = n.child_by_field_name("type_conversion");
        let spec = n.child_by_field_name("format_specifier");
        // `{x=}` shows its own text before the value, and defaults to repr.
        let debug = all(n).iter().any(|c| c.kind() == "=");
        if debug {
            let close = all(n).into_iter().rev().find(|c| c.kind() == "}");
            let end = conv
                .or(spec)
                .or(close)
                .map_or(n.end_byte(), |c| c.start_byte());
            out.push(Piece::Text(self.at(n.start_byte() + 1, end).into()));
        }
        let conversion = match conv.map(|c| self.text(c)) {
            Some("!r") => 114,
            Some("!s") => 115,
            Some("!a") => 97,
            Some(c) => {
                return Err(format!(
                    "line {}: invalid conversion `{c}`",
                    n.start_position().row + 1
                ));
            }
            None if debug && spec.is_none() => 114,
            None => -1,
        };
        if req(n, "expression")?.kind() == "lambda" {
            return Err(format!(
                "line {}: an interpolated lambda needs parentheses",
                n.start_position().row + 1
            ));
        }
        let spec = spec.map(|s| self.format_spec(s)).transpose()?;
        out.push(Piece::Value(Expr {
            kind: E::FormattedValue(bx(value), conversion, spec.map(bx)),
            pos: self.pos(n),
        }));
        Ok(())
    }

    pub(super) fn format_spec(&self, n: Node) -> Res<Expr> {
        let mut pieces = vec![];
        let mut cursor = n.start_byte() + 1; // after `:`
        for c in named(n)
            .into_iter()
            .filter(|c| c.kind() == "format_expression")
        {
            pieces.push(Piece::Text(self.at(cursor, c.start_byte()).into()));
            self.interpolation(c, &mut pieces)?;
            cursor = c.end_byte();
        }
        pieces.push(Piece::Text(self.at(cursor, n.end_byte()).into()));
        Ok(Expr {
            kind: E::JoinedStr(self.joined(pieces, self.pos(n))),
            pos: self.pos(n),
        })
    }
}
