//! Literals whose values ruff's tree does not hold: strings with surrogates, and integers past
//! 64 bits.

use grasp_ir::{Expr, PyStr};

/// The value of a string literal without the `r` prefix, given what is between its quotes.
/// None for an escape Python refuses, which ruff has refused before.
pub fn unescape(raw: &str) -> Option<PyStr> {
    // Newlines are read as \n whatever the file uses.
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = PyStr::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let mut after = rest[i + 1..].chars();
        let e = after.next()?;
        rest = after.as_str();
        let digits = match e {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => 0,
        };
        if digits > 0 {
            // A surrogate is kept, as Python keeps it.
            out.push_code(u32::from_str_radix(rest.get(..digits)?, 16).ok()?)?;
            rest = &rest[digits..];
            continue;
        }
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
                let octal = |c: char| c.is_digit(8);
                let more = rest.chars().take(2).take_while(|c| octal(*c)).count();
                let digits = format!("{e}{}", &rest[..more]);
                out.push_code(u32::from_str_radix(&digits, 8).ok()?)?;
                rest = &rest[more..];
            }
            'N' if rest.starts_with('{') => {
                let end = rest.find('}')?;
                out.push(unicode_names2::character(&rest[1..end])?);
                rest = &rest[end + 1..];
            }
            e => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    out.push_str(rest);
    Some(out)
}

/// Digits in a radix, as decimal digits, however many.
fn decimal(digits: &str, radix: u32) -> String {
    // Little-endian limbs of 10^9.
    let mut limbs: Vec<u64> = vec![0];
    for digit in digits.chars().filter_map(|c| c.to_digit(radix)) {
        let mut carry = u64::from(digit);
        for l in &mut limbs {
            let v = *l * u64::from(radix) + carry;
            *l = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    let mut out = String::new();
    for (i, l) in limbs.iter().rev().enumerate() {
        out.push_str(&match i {
            0 => l.to_string(),
            _ => format!("{l:09}"),
        });
    }
    out
}

/// An integer literal as written, of any size.
pub fn integer(text: &str) -> Expr {
    let lower = text.replace('_', "").to_ascii_lowercase();
    let prefixes = [("0x", 16), ("0o", 8), ("0b", 2)];
    let (digits, radix) = prefixes
        .into_iter()
        .find_map(|(p, radix)| Some((lower.strip_prefix(p)?, radix)))
        .unwrap_or((&lower, 10));
    match i128::from_str_radix(digits, radix) {
        Ok(v) => Expr::Int(v),
        Err(_) => Expr::BigInt(decimal(digits, radix)),
    }
}

#[cfg(test)]
mod tests {
    use super::{integer, unescape};
    use grasp_ir::Expr;

    #[test]
    fn escapes_give_what_python_gives() {
        let codes = |s: &str| unescape(s).map(|s| s.codes().collect::<Vec<_>>());
        assert_eq!(codes(r"\ud800\x41\101"), Some(vec![0xD800, 0x41, 0x41]));
        assert_eq!(codes(r"\0a\18"), Some(vec![0, 0x61, 1, 0x38]));
        assert_eq!(codes(r"\U0001F600\q"), Some(vec![0x1F600, 0x5C, 0x71]));
        assert_eq!(codes("\\\r\né\\n"), Some(vec![0xE9, 10]));
        assert_eq!(codes(r"\N{BULLET}\'"), Some(vec![0x2022, 0x27]));
        assert_eq!(codes(r"\xg0"), None);
        assert_eq!(codes(r"\U00110000"), None);
    }

    #[test]
    fn integers_of_any_size_are_exact() {
        assert_eq!(integer("0xFFFF_FFFF_FFFF_FFFF"), Expr::Int(u64::MAX.into()));
        assert_eq!(integer("0b101"), Expr::Int(5));
        let big = "123456789012345678901234567890123456789012";
        assert_eq!(integer(big), Expr::BigInt(big.into()));
        assert_eq!(
            integer("0x1_0000000000000000_0000000000000000"),
            Expr::BigInt("340282366920938463463374607431768211456".into())
        );
    }
}
