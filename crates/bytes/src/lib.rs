//! Compact bytes: numbers as LEB128, strings by length. A reader never trusts its input:
//! whatever runs past the end, overflows or is not UTF-8 is None, so a damaged file reads as
//! a missing one.

#[derive(Clone, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn with_capacity(n: usize) -> Writer {
        Writer {
            buf: Vec::with_capacity(n),
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    /// Start over, keeping the room it takes.
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn byte(&mut self, b: u8) {
        self.buf.push(b);
    }

    pub fn num(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.buf.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.buf.push(n as u8);
    }

    /// A signed number: small ones of either sign are short.
    pub fn int(&mut self, n: i64) {
        self.num(((n << 1) ^ (n >> 63)) as u64);
    }

    pub fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    /// Bytes with their length.
    pub fn bytes(&mut self, b: &[u8]) {
        self.num(b.len() as u64);
        self.raw(b);
    }

    /// Bytes as they are.
    pub fn raw(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }

    pub fn fixed(&mut self, n: u64) {
        self.raw(&n.to_le_bytes());
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn done(self) -> Vec<u8> {
        self.buf
    }
}

#[derive(Clone)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { rest: bytes }
    }

    /// How many bytes are left.
    pub fn left(&self) -> usize {
        self.rest.len()
    }

    pub fn at_end(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.rest.split_at_checked(n)?;
        self.rest = b;
        Some(a)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.raw(1).map(|b| b[0])
    }

    pub fn num(&mut self) -> Option<u64> {
        // Most are small.
        if let Some((&b @ ..0x80, rest)) = self.rest.split_first() {
            self.rest = rest;
            return Some(b.into());
        }
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            let part = u64::from(b & 0x7f);
            if part << shift >> shift != part {
                return None;
            }
            n |= part << shift;
            if b < 0x80 {
                return Some(n);
            }
        }
        None
    }

    pub fn int(&mut self) -> Option<i64> {
        let n = self.num()?;
        Some((n >> 1) as i64 ^ -((n & 1) as i64))
    }

    /// How many items follow. Each takes a byte or more, so a count past the end is refused
    /// before anything is allocated for it.
    pub fn count(&mut self) -> Option<usize> {
        let n = usize::try_from(self.num()?).ok()?;
        (n <= self.rest.len()).then_some(n)
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.count()?;
        self.raw(n)
    }

    pub fn str(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    pub fn fixed(&mut self) -> Option<u64> {
        let b = self.raw(8)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::{Reader, Writer};

    #[test]
    fn everything_written_reads_back() {
        let nums = [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX];
        let ints = [0, -1, 1, i64::MIN, i64::MAX];
        let mut w = Writer::default();
        nums.iter().for_each(|&n| w.num(n));
        ints.iter().for_each(|&n| w.int(n));
        w.str("é\0");
        w.fixed(7);
        let bytes = w.done();
        let mut r = Reader::new(&bytes);
        nums.iter().for_each(|&n| assert_eq!(r.num(), Some(n)));
        ints.iter().for_each(|&n| assert_eq!(r.int(), Some(n)));
        assert_eq!(r.str(), Some("é\0"));
        assert_eq!(r.fixed(), Some(7));
        assert!(r.at_end());
    }

    #[test]
    fn damaged_bytes_are_refused() {
        assert_eq!(Reader::new(&[0x80]).num(), None);
        assert_eq!(Reader::new(&[0xff; 11]).num(), None);
        assert_eq!(Reader::new(&[5, b'a']).str(), None);
        assert_eq!(Reader::new(&[1, 0xff]).str(), None);
        assert_eq!(Reader::new(&[1, 2, 3]).fixed(), None);
    }
}
