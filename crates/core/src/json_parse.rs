//! Minimal pure-Rust JSON value parser (RFC 8259) for `grasp osv` and `grasp mcp`.
//! Keeps `grasp-core` dependency-free and small.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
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
            Value::Num(n) => out.push_str(&n.to_string()),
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
        u16::from_str_radix(s, 16).map_err(|_| "invalid unicode escape".into())
    }

    fn string(&mut self) -> Result<String, String> {
        if self.next()? != b'"' {
            return Err(format!("expected string at byte {}", self.i));
        }
        let mut out = String::new();
        while let Some(&ch) = self.b.get(self.i) {
            if ch == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if ch == b'\\' {
                self.i += 1;
                match self.next()? {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = self.hex4()?;
                        if (0xD800..=0xDBFF).contains(&hi)
                            && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                        {
                            self.i += 2;
                            let lo = self.hex4()?;
                            let cp = 0x10000
                                + ((u32::from(hi - 0xD800)) << 10)
                                + u32::from(lo.saturating_sub(0xDC00));
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        } else {
                            out.push(char::from_u32(u32::from(hi)).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return Err("invalid JSON escape".into()),
                }
            } else {
                let start = self.i;
                while self.i < self.b.len() && self.b[self.i] != b'"' && self.b[self.i] != b'\\' {
                    self.i += 1;
                }
                let seg = std::str::from_utf8(&self.b[start..self.i])
                    .map_err(|_| "invalid utf-8 in JSON string")?;
                out.push_str(seg);
            }
        }
        Err("unterminated JSON string".into())
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self.i < self.b.len()
            && matches!(
                self.b[self.i],
                b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'
            )
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "invalid JSON number")?;
        let n = s
            .parse::<f64>()
            .map_err(|_| format!("invalid number `{s}`"))?;
        Ok(Value::Num(n))
    }

    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("JSON nesting depth exceeded".into());
        }
        let out = match self.peek().ok_or("unexpected end of JSON")? {
            b'"' => self.string().map(Value::Str),
            b'{' => {
                self.i += 1;
                let mut entries = vec![];
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(Value::Obj(entries));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if self.peek() != Some(b':') {
                        return Err(format!("expected ':' at byte {}", self.i));
                    }
                    self.i += 1;
                    let v = self.value()?;
                    entries.push((k, v));
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(format!("expected ',' or '}}' at byte {}", self.i)),
                    }
                }
                Ok(Value::Obj(entries))
            }
            b'[' => {
                self.i += 1;
                let mut items = vec![];
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(Value::Arr(items));
                }
                loop {
                    items.push(self.value()?);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(format!("expected ',' or ']' at byte {}", self.i)),
                    }
                }
                Ok(Value::Arr(items))
            }
            b't' => self.expect(b"true").map(|()| Value::Bool(true)),
            b'f' => self.expect(b"false").map(|()| Value::Bool(false)),
            b'n' => self.expect(b"null").map(|()| Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            c => Err(format!("unexpected byte '{}' at {}", c as char, self.i)),
        };
        self.depth -= 1;
        out
    }
}

pub fn parse(input: &str) -> Result<Value, String> {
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
    fn what_is_written_reads_the_same() {
        let text = "{\n  \"a\": [\n    1.5,\n    \"\u{e9}\\n\\\"\",\n    null\n  ],\n  \"b\": {},\n  \"c\": 7\n}";
        assert_eq!(parse(text).unwrap().pretty(), text);
    }
}
