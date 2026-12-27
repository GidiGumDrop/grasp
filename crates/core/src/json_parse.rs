//! A JSON reader (RFC 8259) for reports, external facts, settings and what MCP clients send.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// As it was written: settings that grasp rewrites keep every digit.
    Num(String),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    /// The entry called `key`: the last one, as other readers have it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let named = |(k, v)| (k == key).then_some(v);
        self.as_obj()?
            .iter()
            .rev()
            .map(|(k, v)| (k, v))
            .find_map(named)
    }

    /// A whole number, however it is written: `3`, `3.0` or `3e0`.
    pub fn as_int(&self) -> Option<i64> {
        let Value::Num(n) = self else {
            return None;
        };
        n.parse().ok().or_else(|| {
            let n: f64 = n.parse().ok()?;
            // Past this, not every whole number is one of these.
            (n.fract() == 0.0 && n.abs() <= 9e15).then_some(n as i64)
        })
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(xs) => Some(xs.as_slice()),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Obj(xs) => Some(xs.as_slice()),
            _ => None,
        }
    }

    /// As people write it: two spaces deep, and text as it is.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    /// All in one line.
    pub fn inline(&self) -> String {
        let all = |xs: Vec<String>| xs.join(", ");
        match self {
            Value::Arr(xs) => format!("[{}]", all(xs.iter().map(Value::inline).collect())),
            Value::Obj(xs) => {
                let entry = |(k, v): &(String, Value)| {
                    format!("{}: {}", Value::Str(k.clone()).pretty(), v.inline())
                };
                format!("{{{}}}", all(xs.iter().map(entry).collect()))
            }
            one => one.pretty(),
        }
    }

    fn write(&self, out: &mut String, depth: usize) {
        let mut list = |ends: [char; 2], n: usize, item: &mut dyn FnMut(&mut String, usize)| {
            out.push(ends[0]);
            for i in 0..n {
                out.push_str(if i > 0 { ",\n" } else { "\n" });
                out.push_str(&"  ".repeat(depth + 1));
                item(out, i);
            }
            if n > 0 {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
            }
            out.push(ends[1]);
        };
        match self {
            Value::Arr(xs) => list(['[', ']'], xs.len(), &mut |out, i| {
                xs[i].write(out, depth + 1)
            }),
            Value::Obj(xs) => list(['{', '}'], xs.len(), &mut |out, i| {
                text(out, &xs[i].0);
                out.push_str(": ");
                xs[i].1.write(out, depth + 1);
            }),
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Num(n) => out.push_str(n),
            Value::Str(s) => text(out, s),
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

fn text(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

const MAX_DEPTH: usize = 64;

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }

    fn next(&mut self) -> Result<u8, String> {
        let ch = *self.b.get(self.i).ok_or("unexpected end of JSON")?;
        self.i += 1;
        Ok(ch)
    }

    fn expect(&mut self, want: &[u8]) -> Result<(), String> {
        let Some(end) = self.i.checked_add(want.len()) else {
            return Err(format!("invalid JSON literal at byte {}", self.i));
        };
        if self.b.get(self.i..end) == Some(want) {
            self.i = end;
            Ok(())
        } else {
            Err(format!("invalid JSON literal at byte {}", self.i))
        }
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .b
            .get(self.i..self.i + 4)
            .ok_or("truncated unicode escape")?;
        self.i += 4;
        let s = std::str::from_utf8(slice).map_err(|_| "invalid unicode escape")?;
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid unicode escape".into());
        }
        u16::from_str_radix(s, 16).map_err(|_| "invalid unicode escape".into())
    }

    /// What `\u` begins: one character, which may take two escapes.
    fn escaped(&mut self) -> Result<char, String> {
        let first = self.hex4()?;
        if (0xD800..=0xDBFF).contains(&first) && self.b[self.i..].starts_with(b"\\u") {
            let back = self.i;
            self.i += 2;
            let second = self.hex4()?;
            if let Some(Ok(c)) = char::decode_utf16([first, second]).next() {
                return Ok(c);
            }
            // Half a pair, before something that stands for itself.
            self.i = back;
        }
        Ok(char::from_u32(u32::from(first)).unwrap_or('\u{FFFD}'))
    }

    fn string(&mut self) -> Result<String, String> {
        if self.next()? != b'"' {
            return Err(format!("expected string at byte {}", self.i - 1));
        }
        let mut out = String::new();
        loop {
            let start = self.i;
            let ends = |b: &u8| matches!(b, b'"' | b'\\');
            let len = self.b[start..].iter().position(ends);
            self.i += len.ok_or("unterminated JSON string")?;
            let plain = std::str::from_utf8(&self.b[start..self.i]);
            out.push_str(plain.map_err(|_| "invalid utf-8 in JSON string")?);
            if self.next()? == b'"' {
                return Ok(out);
            }
            out.push(match self.next()? {
                c @ (b'"' | b'\\' | b'/') => c.into(),
                b'b' => '\x08',
                b'f' => '\x0c',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => self.escaped()?,
                _ => return Err(format!("invalid JSON escape at byte {}", self.i - 1)),
            });
        }
    }

    /// Passes over digits, of which there must be one.
    fn digits(&mut self) -> Result<(), String> {
        let rest = &self.b[self.i..];
        let n = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        self.i += n;
        match n {
            0 => Err(format!("invalid number at byte {}", self.i)),
            _ => Ok(()),
        }
    }

    fn eat(&mut self, any: &[u8]) -> bool {
        let is = self.b.get(self.i).is_some_and(|b| any.contains(b));
        self.i += usize::from(is);
        is
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        self.eat(b"-");
        if !self.eat(b"0") {
            self.digits()?;
        }
        if self.eat(b".") {
            self.digits()?;
        }
        if self.eat(b"eE") {
            self.eat(b"+-");
            self.digits()?;
        }
        let text = String::from_utf8_lossy(&self.b[start..self.i]);
        Ok(Value::Num(text.into_owned()))
    }

    /// The items of a list up to `end`, each read by `item`.
    fn list(
        &mut self,
        end: u8,
        item: &mut dyn FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        self.i += 1;
        if self.peek() == Some(end) {
            self.i += 1;
            return Ok(());
        }
        loop {
            item(self)?;
            let found = self.peek();
            if found != Some(b',') && found != Some(end) {
                let (end, at) = (end as char, self.i);
                return Err(format!("expected ',' or '{end}' at byte {at}"));
            }
            self.i += 1;
            if found == Some(end) {
                return Ok(());
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("JSON nesting depth exceeded".into());
        }
        let out = match self.peek().ok_or("unexpected end of JSON")? {
            b'"' => self.string().map(Value::Str),
            b'{' => {
                let mut entries = vec![];
                self.list(b'}', &mut |p| {
                    p.ws();
                    let k = p.string()?;
                    if p.peek() != Some(b':') {
                        return Err(format!("expected ':' at byte {}", p.i));
                    }
                    p.i += 1;
                    entries.push((k, p.value()?));
                    Ok(())
                })?;
                Ok(Value::Obj(entries))
            }
            b'[' => {
                let mut items = vec![];
                self.list(b']', &mut |p| {
                    items.push(p.value()?);
                    Ok(())
                })?;
                Ok(Value::Arr(items))
            }
            b't' => self.expect(b"true").map(|()| Value::Bool(true)),
            b'f' => self.expect(b"false").map(|()| Value::Bool(false)),
            b'n' => self.expect(b"null").map(|()| Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(format!("expected a JSON value at byte {}", self.i)),
        };
        self.depth -= 1;
        out
    }
}

/// Where in `input` the value is that the keys in `path` lead to: its first byte, and the one
/// after its last.
pub fn span(input: &str, path: &[&str]) -> Option<(usize, usize)> {
    spans(input, path).pop()
}

/// The same for each value that `path` leads to, in which `*` is every item of a list. None are
/// found in what is not JSON.
pub fn spans(input: &str, path: &[&str]) -> Vec<(usize, usize)> {
    let mark = input.len() - input.trim_start_matches('\u{feff}').len();
    match parse(input) {
        Ok(_) => spans_from(input.as_bytes(), mark, path).unwrap_or_default(),
        Err(_) => vec![],
    }
}

fn spans_from(b: &[u8], i: usize, path: &[&str]) -> Result<Vec<(usize, usize)>, String> {
    let mut p = Parser { b, i, depth: 0 };
    let first = p.peek();
    let Some((key, below)) = path.split_first() else {
        let start = p.i;
        p.value()?;
        return Ok(vec![(start, p.i)]);
    };
    let mut found = vec![];
    match first {
        Some(b'{') => p.list(b'}', &mut |p| {
            p.ws();
            let k = p.string()?;
            p.ws();
            p.expect(b":")?;
            if k == *key {
                found = spans_from(b, p.i, below)?;
            }
            p.value().map(|_| ())
        })?,
        Some(b'[') if *key == "*" => p.list(b']', &mut |p| {
            found.extend(spans_from(b, p.i, below)?);
            p.value().map(|_| ())
        })?,
        _ => {}
    }
    Ok(found)
}

pub fn parse(input: &str) -> Result<Value, String> {
    // Windows tools begin a file with this mark.
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut p = Parser {
        b: input.as_bytes(),
        i: 0,
        depth: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("trailing bytes at {}", p.i));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects_arrays_and_escapes() {
        let v = parse(r#"{"a": [1, "x\n\"y\"", true, null, {"k": "v"}]}"#).unwrap();
        let arr = v.get("a").and_then(Value::as_arr).unwrap();
        assert_eq!(arr.len(), 5);
        assert_eq!(arr[1].as_str(), Some("x\n\"y\""));
        assert_eq!(arr[2].as_bool(), Some(true));
        assert_eq!(arr[4].get("k").and_then(Value::as_str), Some("v"));
    }

    #[test]
    fn empty_lists_are_not_nesting() {
        let many = |item: &str| format!("[{}]", vec![item; 500].join(","));
        assert!(parse(&many("[]")).is_ok());
        assert!(parse(&many("{}")).is_ok());
        let deep = |n: usize| "[".repeat(n) + &"]".repeat(n);
        assert!(parse(&deep(MAX_DEPTH)).is_ok());
        assert!(parse(&deep(MAX_DEPTH + 1)).is_err());
        assert!(parse(&"[".repeat(1_000_000)).is_err());
    }

    #[test]
    fn escapes_stand_for_one_character_each() {
        let read = |text: &str| parse(text).map(|v| v.as_str().unwrap_or("").to_string());
        assert_eq!(read(r#""\ud83d\ude00""#).unwrap(), "\u{1f600}");
        assert_eq!(read(r#""\ud83d\u0041""#).unwrap(), "\u{fffd}A");
        assert_eq!(read(r#""\ud83dx""#).unwrap(), "\u{fffd}x");
        assert!(read(r#""\u+123""#).is_err());
        assert!(read(r#""\x""#).is_err());
        assert!(read("\"open").is_err());
    }

    #[test]
    fn numbers_keep_their_digits() {
        for n in ["9007199254740993", "-0", "1.0", "1e400", "0.1E-7"] {
            assert_eq!(parse(n).unwrap().pretty(), n);
        }
        for bad in ["01", "1.", ".5", "-", "1e", "+1", "0x1", "1 2"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let int = |n: &str| parse(n).unwrap().as_int();
        assert_eq!(int("9007199254740993"), Some(9_007_199_254_740_993));
        assert_eq!((int("3.0"), int("-2e2")), (Some(3), Some(-200)));
        assert_eq!((int("0.5"), int("1e400")), (None, None));
    }

    #[test]
    fn the_last_of_two_entries_counts() {
        let v = parse("\u{feff}{\"a\": 1, \"a\": 2}").unwrap();
        assert_eq!(v.get("a").and_then(Value::as_int), Some(2));
    }

    #[test]
    fn what_is_written_reads_the_same() {
        let text = "{\n  \"a\": [\n    1.5,\n    \"\u{e9}\\n\\\"\",\n    null\n  ],\n  \"b\": {},\n  \"c\": 7\n}";
        assert_eq!(parse(text).unwrap().pretty(), text);
    }
}
