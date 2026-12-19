//! A source file's text as UTF-8, decoded as CPython's tokenizer decodes it: by the codec a
//! `coding:` comment on its first or second line names (PEP 263), else as UTF-8. This mirrors
//! `decode_str`, `check_coding_spec` and `get_normal_name` in CPython's Parser/tokenizer.
//!
//! The codecs decoded here are UTF-8 and every ASCII-compatible single-byte codec, by tables
//! generated from Python's own (scripts/gen-codecs). Any other (multi-byte, UTF-16, EBCDIC) is
//! refused: such a file does not parse here, though CPython reads it.

mod tables;

use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Utf8,
    /// Index into the tables of bytes 0x80-0xFF.
    Table(usize),
    Unsupported,
}

const BOM: &[u8] = b"\xEF\xBB\xBF";
const UNDEFINED: u16 = 0xFFFF;

/// The source as UTF-8, a byte order mark kept: as it is when no codec is named, else decoded.
pub fn decode(source: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    let bom = source.starts_with(BOM);
    let body = &source[if bom { BOM.len() } else { 0 }..];
    let (first, rest) = line(body);
    let mut spec = cookie(&first, first.len() - 1);
    if spec.is_none() && !is_code(&first) && !rest.is_empty() {
        // The second line counts its newline: a quirk of CPython's that changes nothing here.
        let (second, _) = line(rest);
        spec = cookie(&second, second.len());
    }
    let Some(spec) = spec else {
        return utf8(source);
    };
    if bom {
        return match spec.as_str() {
            "utf-8" => utf8(source),
            _ => Err(format!("SyntaxError: encoding problem: {spec} with BOM")),
        };
    }
    if spec == "utf-8" {
        return utf8(source);
    }
    match lookup(&spec) {
        Some(Codec::Utf8) => utf8(source),
        Some(Codec::Table(t)) => {
            let upper = &tables::UPPER[t * 16..t * 16 + 16];
            let mut out = String::with_capacity(source.len() + source.len() / 4);
            for (i, &b) in source.iter().enumerate() {
                if b < 0x80 {
                    out.push(b as char);
                    continue;
                }
                let v = upper[(b as usize - 0x80) / 8][(b as usize) % 8];
                match char::from_u32(v as u32).filter(|_| v != UNDEFINED) {
                    Some(c) => out.push(c),
                    None => {
                        return Err(format!(
                            "SyntaxError: '{spec}' codec can't decode byte 0x{b:02x} in position {i}"
                        ));
                    }
                }
            }
            Ok(Cow::Owned(out.into_bytes()))
        }
        Some(Codec::Unsupported) => Err(format!(
            "SyntaxError: source encoding {spec} is not supported"
        )),
        None => Err(format!("SyntaxError: unknown encoding: {spec}")),
    }
}

fn utf8(source: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    std::str::from_utf8(source).map_err(|e| format!("SyntaxError: {e}"))?;
    Ok(Cow::Borrowed(source))
}

/// The first line, its line break read as `\n` (CPython translates `\r\n` and `\r` first) and
/// one added where the text has none, and the text after it.
fn line(text: &[u8]) -> (Vec<u8>, &[u8]) {
    let end = text.iter().position(|&c| c == b'\n' || c == b'\r');
    let Some(end) = end else {
        let mut l = text.to_vec();
        l.push(b'\n');
        return (l, &[]);
    };
    let next = if text[end] == b'\r' && text.get(end + 1) == Some(&b'\n') {
        end + 2
    } else {
        end + 1
    };
    let mut l = text[..end].to_vec();
    l.push(b'\n');
    (l, &text[next..])
}

/// The codec a line's `coding[:=]` comment names, normalized: `get_coding_spec`, for a line
/// that ends in `\n`, of which `size` bytes are searched.
fn cookie(line: &[u8], size: usize) -> Option<String> {
    let n = size.saturating_sub(6);
    let mut i = 0;
    // It must be in a comment, and the comment alone on its line.
    while i < n {
        match line[i] {
            b'#' => break,
            b' ' | b'\t' | 0x0C => i += 1,
            _ => return None,
        }
    }
    while i < n {
        let t = &line[i..];
        if t.starts_with(b"coding") && matches!(t[6], b':' | b'=') {
            let mut j = 7;
            while matches!(t[j], b' ' | b'\t') {
                j += 1;
            }
            let begin = j;
            while t[j].is_ascii_alphanumeric() || matches!(t[j], b'-' | b'_' | b'.') {
                j += 1;
            }
            if j > begin {
                return Some(normal_name(&t[begin..j]));
            }
        }
        i += 1;
    }
    None
}

/// `get_normal_name`: spellings of UTF-8 and Latin-1 in their usual form, others as written.
fn normal_name(s: &[u8]) -> String {
    let buf: String = s
        .iter()
        .take(12)
        .map(|&c| {
            if c == b'_' {
                '-'
            } else {
                (c as char).to_ascii_lowercase()
            }
        })
        .collect();
    if buf == "utf-8" || buf.starts_with("utf-8-") {
        return "utf-8".into();
    }
    let latin = ["latin-1", "iso-8859-1", "iso-latin-1"];
    if latin
        .iter()
        .any(|l| buf == *l || buf.starts_with(&format!("{l}-")))
    {
        return "iso-8859-1".into();
    }
    String::from_utf8_lossy(s).into_owned()
}

/// Whether a line holds anything but blanks and a comment, after which the second line is not
/// searched.
fn is_code(line: &[u8]) -> bool {
    for &c in line {
        match c {
            b'#' | b'\n' | b'\r' => return false,
            b' ' | b'\t' | 0x0C => {}
            _ => return true,
        }
    }
    false
}

/// The codec a name gives in Python's registry: lower case, each run of other characters than
/// letters, digits and `.` one `_`, then an alias or a module of `encodings`.
fn lookup(name: &str) -> Option<Codec> {
    let mut norm = String::new();
    let mut punct = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            if punct && !norm.is_empty() {
                norm.push('_');
            }
            norm.push(c.to_ascii_lowercase());
            punct = false;
        } else {
            punct = true;
        }
    }
    let find = |n: &str| {
        tables::NAMES
            .binary_search_by(|(k, _)| k.cmp(&n))
            .ok()
            .map(|i| tables::NAMES[i].1)
    };
    find(&norm).or_else(|| find(&norm.replace('.', "_")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_for_search() {
        assert!(tables::NAMES.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn cookies() {
        let d = |s: &[u8]| decode(s).map(|c| String::from_utf8(c.into_owned()).unwrap());
        assert_eq!(
            d(b"# coding: latin-1\nx = '\xe9'\n").unwrap(),
            "# coding: latin-1\nx = 'é'\n"
        );
        assert_eq!(
            d(b"#!/bin/py\n# vim: fileencoding=cp1252 :\n'\x80'").unwrap(),
            "#!/bin/py\n# vim: fileencoding=cp1252 :\n'€'"
        );
        assert_eq!(
            d(b"# \xff\n# coding: latin-1\n").unwrap(),
            "# ÿ\n# coding: latin-1\n"
        );
        assert!(d(b"x = 1\n# coding: latin-1\n'\xe9'\n").is_err());
        assert!(d(b"#\n#\n# coding: latin-1\n'\xe9'\n").is_err());
        assert!(
            d(b"\xef\xbb\xbf# coding: latin-1\n")
                .unwrap_err()
                .contains("with BOM")
        );
        assert!(d(b"# coding: nope\n").unwrap_err().contains("unknown"));
        assert!(
            d(b"# coding: shift_jis\n")
                .unwrap_err()
                .contains("not supported")
        );
        assert!(d(b"# coding: cp1252\n'\x81'\n").is_err());
        assert_eq!(d(b"# coding: UTF_8\n").unwrap(), "# coding: UTF_8\n");
    }
}
