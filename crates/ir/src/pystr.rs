//! A Python `str` preserving lone surrogates without pairing them.

/// A Python `str`: UTF-8, except that a lone surrogate, which a Python string can hold and a Rust
/// one cannot, is encoded by itself in three bytes, as Python's `surrogatepass` handler does.
/// Two surrogates in a row stay two code points, as they do in Python: they are never paired.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PyStr(Vec<u8>);

impl PyStr {
    pub fn new() -> PyStr {
        PyStr(Vec::new())
    }

    pub fn from_utf8(s: &str) -> PyStr {
        PyStr(s.as_bytes().to_vec())
    }

    pub fn push(&mut self, c: char) {
        let mut buf = [0; 4];
        self.0.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }

    pub fn push_str(&mut self, s: &str) {
        self.0.extend_from_slice(s.as_bytes());
    }

    pub fn push_py(&mut self, s: &PyStr) {
        self.0.extend_from_slice(&s.0);
    }

    /// Appends a code point, which may be a surrogate (U+D800 to U+DFFF). None past U+10FFFF.
    pub fn push_code(&mut self, v: u32) -> Option<()> {
        if (0xD800..0xE000).contains(&v) {
            self.0.extend([
                0xE0 | (v >> 12) as u8,
                0x80 | ((v >> 6) & 0x3F) as u8,
                0x80 | (v & 0x3F) as u8,
            ]);
            return Some(());
        }
        self.push(char::from_u32(v)?);
        Some(())
    }

    /// The text, unless it holds a surrogate.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// The encoded bytes, which are UTF-8 unless the text holds a surrogate.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The code points, surrogates included.
    pub fn codes(&self) -> impl Iterator<Item = u32> + '_ {
        let b = &self.0;
        let mut i = 0;
        std::iter::from_fn(move || {
            let lead = *b.get(i)?;
            let (n, init) = match lead {
                0..0x80 => (1, lead as u32),
                0xC0..0xE0 => (2, (lead & 0x1F) as u32),
                0xE0..0xF0 => (3, (lead & 0x0F) as u32),
                _ => (4, (lead & 0x07) as u32),
            };
            let v = b[i + 1..i + n]
                .iter()
                .fold(init, |v, c| (v << 6) | (c & 0x3F) as u32);
            i += n;
            Some(v)
        })
    }

    /// The first `n` code points, as `s[:n]` gives them.
    pub fn prefix(&self, n: usize) -> PyStr {
        let mut out = PyStr::new();
        for v in self.codes().take(n) {
            out.push_code(v).expect("a code point it held");
        }
        out
    }

    /// The text with each surrogate written as `<U+XXXX>`, as grasp quotes what is not printable.
    pub fn to_marked(&self) -> String {
        match self.as_str() {
            Some(s) => s.to_string(),
            None => self
                .codes()
                .map(|v| match char::from_u32(v) {
                    Some(c) => c.to_string(),
                    None => format!("<U+{v:04X}>"),
                })
                .collect(),
        }
    }
}

impl From<String> for PyStr {
    fn from(s: String) -> PyStr {
        PyStr(s.into_bytes())
    }
}

impl From<&str> for PyStr {
    fn from(s: &str) -> PyStr {
        PyStr(s.as_bytes().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::PyStr;

    #[test]
    fn surrogates_stay_apart_and_round_trip() {
        let mut s = PyStr::from("é");
        s.push_code(0xD83D).unwrap();
        s.push_code(0xDE00).unwrap();
        s.push('😀');
        assert_eq!(s.as_str(), None);
        assert_eq!(
            s.codes().collect::<Vec<_>>(),
            [0xE9, 0xD83D, 0xDE00, 0x1F600]
        );
        assert_eq!(
            s.as_bytes(),
            "é".bytes()
                .chain([0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80])
                .chain("😀".bytes())
                .collect::<Vec<_>>()
        );
        assert_eq!(s.prefix(2).codes().collect::<Vec<_>>(), [0xE9, 0xD83D]);
        assert_eq!(s.to_marked(), "é<U+D83D><U+DE00>😀");
        assert_eq!(PyStr::from("ab").prefix(5), PyStr::from("ab"));
    }
}
