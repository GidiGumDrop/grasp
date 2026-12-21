//! String and number literals, decoded to the values CPython gives them.

use crate::ast::Const;
use grasp_ir::PyStr;

/// A literal's prefix: `r`, `b`, `f` and `t` (in any case and order; `u` changes nothing).
#[derive(Clone, Copy, Default)]
pub struct Prefix {
    pub raw: bool,
    pub bytes: bool,
    pub f: bool,
    /// A template string (PEP 750): interpolated as an f-string is, but kept apart.
    pub t: bool,
}

impl Prefix {
    pub fn parse(start: &str) -> Result<Prefix, String> {
        let mut p = Prefix::default();
        for c in start.trim_end_matches(['"', '\'']).chars() {
            match c.to_ascii_lowercase() {
                'r' => p.raw = true,
                'b' => p.bytes = true,
                'f' => p.f = true,
                't' => p.t = true,
                'u' if start.trim_end_matches(['"', '\'']).len() == 1 => {}
                _ => return Err(format!("unsupported string prefix `{start}`")),
            }
        }
        Ok(p)
    }
}

/// The text of a literal's content (between the quotes, or between interpolations), decoded.
pub fn decode(raw_text: &str, p: Prefix) -> Result<PyStr, String> {
    // Newlines are read as \n whatever the file uses.
    let text = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let text = if p.f || p.t {
        text.replace("{{", "{").replace("}}", "}")
    } else {
        text
    };
    if p.raw {
        return Ok(text.into());
    }
    let mut out = PyStr::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = it.next() else {
            out.push('\\');
            break;
        };
        let digits = |n: usize, radix: u32, it: &mut std::iter::Peekable<std::str::Chars>| {
            let mut s = String::new();
            while s.len() < n && it.peek().is_some_and(|d| d.is_digit(radix)) {
                if let Some(ch) = it.next() {
                    s.push(ch);
                }
            }
            s
        };
        match e {
            '\n' => {}
            '\\' | '\'' | '"' => out.push(e),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'f' => out.push('\x0c'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0b'),
            '0'..='7' => {
                let s = format!("{e}{}", digits(2, 8, &mut it));
                let v = u32::from_str_radix(&s, 8).expect("octal digits");
                out.push(char::from_u32(v).expect("at most 0o777"));
            }
            'x' | 'u' | 'U' if !(p.bytes && e != 'x') => {
                let n = match e {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let s = digits(n, 16, &mut it);
                let v = u32::from_str_radix(&s, 16).ok().filter(|_| s.len() == n);
                // A surrogate is kept, as Python keeps it.
                if v.and_then(|v| out.push_code(v)).is_none() {
                    return Err(format!("invalid \\{e} escape"));
                }
            }
            'N' if !p.bytes && it.peek() == Some(&'{') => {
                it.next();
                let mut name = String::new();
                loop {
                    match it.next() {
                        Some('}') => break,
                        Some(c) => name.push(c),
                        None => return Err("unterminated \\N{".into()),
                    }
                }
                match character(&name) {
                    Some(ch) => out.push(ch),
                    None => return Err(format!("unknown character name `{name}`")),
                }
            }
            e => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    Ok(out)
}

/// The character a `\N{..}` name gives, as CPython finds it: any case, otherwise exact.
fn character(name: &str) -> Option<char> {
    let ch = unicode_names2::character(name)?;
    let upper = name.to_ascii_uppercase();
    let official = unicode_names2::name(ch).map(|n| n.to_string());
    if official.as_deref() == Some(upper.as_str()) {
        return Some(ch);
    }
    // Otherwise an alias, which are written as names are: words of A-Z, 0-9 and medial hyphens,
    // one space apart. A loose spelling of the official name is not one.
    let squash = |s: &str| s.replace([' ', '-'], "");
    let words = upper.split(' ').all(|w| {
        !w.is_empty()
            && !w.starts_with('-')
            && !w.ends_with('-')
            && w.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    });
    (words && official.is_none_or(|o| squash(&o) != squash(&upper))).then_some(ch)
}

/// Whether a number is written as Python's grammar allows: `_` only between digits, no
/// leading zeros on decimal integers, and nothing after the digits but `j`.
pub fn valid_number(text: &str) -> bool {
    fn digits(s: &str, ok: impl Fn(u8) -> bool) -> bool {
        !s.is_empty()
            && !s.starts_with('_')
            && !s.ends_with('_')
            && !s.contains("__")
            && s.bytes().all(|c| c == b'_' || ok(c))
    }
    let lower = text.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return digits(rest.strip_prefix('_').unwrap_or(rest), |c| {
                (c as char).is_digit(radix)
            });
        }
    }
    let body = lower.strip_suffix('j').unwrap_or(&lower);
    let (mantissa, exponent) = match body.split_once('e') {
        Some((m, e)) => (m, Some(e.strip_prefix(['+', '-']).unwrap_or(e))),
        None => (body, None),
    };
    if exponent.is_some_and(|e| !digits(e, |c| c.is_ascii_digit())) {
        return false;
    }
    let dec = |s: &str| digits(s, |c| c.is_ascii_digit());
    match mantissa.split_once('.') {
        Some((a, b)) => {
            (a.is_empty() || dec(a)) && (b.is_empty() || dec(b)) && !(a.is_empty() && b.is_empty())
        }
        None => {
            let float = exponent.is_some() || body.len() != lower.len();
            dec(mantissa)
                && (float
                    || !mantissa.starts_with('0')
                    || mantissa.bytes().all(|c| c == b'0' || c == b'_'))
        }
    }
}

/// Digits in a radix, as decimal digits, however many.
fn decimal(digits: &str, radix: u32) -> String {
    // Little-endian limbs of 10^9.
    let mut limbs: Vec<u64> = vec![0];
    for c in digits.chars() {
        let mut carry = c.to_digit(radix).expect("checked digits") as u64;
        for l in limbs.iter_mut() {
            let v = *l * radix as u64 + carry;
            *l = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    let mut out = limbs.last().expect("never empty").to_string();
    for l in limbs.iter().rev().skip(1) {
        out.push_str(&format!("{l:09}"));
    }
    out
}

/// An integer, float or complex literal.
pub fn number(text: &str) -> Const {
    let t = text.replace('_', "");
    let lower = t.to_ascii_lowercase();
    let parsed = if let Some(h) = lower.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()
    } else if let Some(o) = lower.strip_prefix("0o") {
        i128::from_str_radix(o, 8).ok()
    } else if let Some(b) = lower.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()
    } else if lower.bytes().all(|c| c.is_ascii_digit()) {
        lower.parse().ok()
    } else {
        None
    };
    if let Some(n) = parsed {
        return Const::Int(n);
    }
    let radix = [("0x", 16), ("0o", 8), ("0b", 2)]
        .into_iter()
        .find(|(p, _)| lower.starts_with(p));
    match radix {
        Some((p, r)) => Const::BigInt(decimal(&lower[p.len()..], r)),
        None if lower.bytes().all(|c| c.is_ascii_digit()) => Const::BigInt(decimal(&lower, 10)),
        None => Const::Number(text.to_string()),
    }
}
