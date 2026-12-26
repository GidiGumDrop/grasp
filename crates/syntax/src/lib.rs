//! What every extractor shares: reading text to tokens and tokens to a tree, deep recursion,
//! and parsing many files on all cores.

pub mod cursor;
pub mod flow;
pub mod mention;
pub mod scan;
pub mod tree;

/// Quote a string for use inside pre-rendered ASP node terms (`local("f","x")`).
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("<U+{:04X}>", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// First 8 bytes of a digest rendered as 16 lowercase hex chars (one allocation).
pub fn hex8(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 16];
    for (i, &b) in digest.iter().take(8).enumerate() {
        buf[i * 2] = HEX[(b >> 4) as usize];
        buf[i * 2 + 1] = HEX[(b & 0x0f) as usize];
    }
    String::from_utf8(buf.to_vec()).expect("hex is ASCII")
}

/// What a string's text stands for: `\n` is a line's end, `\x41` an `A`. Escapes that say nothing
/// valid are left as they are.
pub fn unescape(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\\') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        out.push_str(before);
        let (c, len) = escaped(after);
        match c {
            Some(c) => out.push(c),
            None if len == 0 => out.push('\\'),
            None => {}
        }
        rest = after.get(len..).unwrap_or("");
    }
    out.push_str(rest);
    out.into()
}

/// The character that stands after a backslash, if any does, and how much of the text says so.
fn escaped(text: &str) -> (Option<char>, usize) {
    let digits = |from: usize, len: usize, radix: u32| {
        let code = text.get(from..from + len);
        let code = code.and_then(|t| u32::from_str_radix(t, radix).ok());
        (code.and_then(char::from_u32), from + len)
    };
    let Some(c) = text.chars().next() else {
        return (None, 0);
    };
    let plain = |to: char| (Some(to), 1);
    let read = match c {
        'n' => plain('\n'),
        't' => plain('\t'),
        'r' => plain('\r'),
        'a' => plain('\x07'),
        'b' => plain('\x08'),
        'f' => plain('\x0c'),
        'v' => plain('\x0b'),
        '\n' => return (None, 1),
        'x' => digits(1, 2, 16),
        'u' if text[1..].starts_with('{') => {
            let end = text.find('}').unwrap_or(2);
            let (c, to) = digits(2, end - 2, 16);
            (c, to + 1)
        }
        'u' => digits(1, 4, 16),
        'U' => digits(1, 8, 16),
        '0'..='7' => match digits(0, 3, 8) {
            (Some(c), len) => (Some(c), len),
            _ if c == '0' => plain('\0'),
            _ => plain(c),
        },
        _ => (Some(c), c.len_utf8()),
    };
    match read {
        (None, _) => (None, 0),
        found => found,
    }
}

/// How deep a walk is in one expression. Each call of a chain keeps the expression it is called
/// on, so a long chain would keep the square of its length. Of what goes deeper than anyone
/// writes, the innermost part is not known.
#[derive(Default)]
pub struct Nested(std::cell::Cell<u32>);

impl Nested {
    const MOST: u32 = 400;

    /// `f` of the walk `w`, one level further down, unless that is too deep.
    pub fn down<W, R>(
        w: &mut W,
        nested: impl Fn(&W) -> &Nested,
        f: impl FnOnce(&mut W) -> R,
    ) -> Option<R> {
        let depth = nested(w).0.get();
        if depth == Self::MOST {
            return None;
        }
        nested(w).0.set(depth + 1);
        let out = deep(|| f(w));
        nested(w).0.set(depth);
        Some(out)
    }
}

/// Runs `f` with stack to spare, however deeply the tree nests.
pub fn deep<R>(f: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(128 * 1024, 4 * 1024 * 1024, f)
}

/// `f` of every item, in their order, spread over the cores.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < 8 {
        return items.iter().map(f).collect();
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return mine;
                        };
                        mine.push((i, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("a worker thread panicked"))
            .collect()
    });
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, r) in done.into_iter().flatten() {
        out[i] = Some(r);
    }
    out.into_iter()
        .map(|r| r.expect("every item done"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn par_map_keeps_the_order() {
        let xs: Vec<u64> = (0..1000).collect();
        assert_eq!(
            super::par_map(&xs, |x| x * 2),
            xs.iter().map(|x| x * 2).collect::<Vec<_>>()
        );
        assert_eq!(super::par_map(&xs[..3], |x| x + 1), vec![1, 2, 3]);
    }
}
