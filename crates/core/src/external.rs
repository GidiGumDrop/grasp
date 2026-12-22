//! External JSONL facts and minimal JSON parsing for `external(Pred, Arity)` declarations.
//!
//! Each line is either a header `{"commit": "<sha>"}` or a fact
//! `{"fact": "covered", "args": ["src/a.py", 120]}`. When a header commit does not match the
//! repository's current HEAD, the file's facts are treated as stale and ignored so rules that
//! depend on them report unknown instead of silently passing.

use grasp_link::q;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// Facts from outside the source tree: which there are, which predicates that covers, and
/// what was wrong with their files.
#[derive(Default)]
pub(crate) struct ExternalData {
    pub facts: Vec<String>,
    pub provided: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Str(String),
    Bool(bool),
    Null,
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat(b'"') {
            return Err("expected '\"'".into());
        }
        let mut out = String::new();
        while let Some(&b) = self.s.get(self.i) {
            self.i += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self.s.get(self.i).copied().ok_or("truncated escape")?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let u = self.hex4()?;
                            let c = if (0xD800..=0xDBFF).contains(&u)
                                && self.s[self.i..].starts_with(b"\\u")
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return Err("invalid surrogate pair".into());
                                }
                                let code = 0x10000
                                    + (((u - 0xD800) as u32) << 10)
                                    + ((lo - 0xDC00) as u32);
                                char::from_u32(code).ok_or("invalid code point")?
                            } else {
                                char::from_u32(u as u32).ok_or("invalid unicode escape")?
                            };
                            out.push(c);
                        }
                        _ => return Err("unknown JSON escape".into()),
                    }
                }
                c if c < 0x80 => out.push(c as char),
                _ => {
                    let rest =
                        std::str::from_utf8(&self.s[self.i - 1..]).map_err(|_| "bad utf-8")?;
                    let c = rest.chars().next().ok_or("truncated utf-8")?;
                    self.i += c.len_utf8() - 1;
                    out.push(c);
                }
            }
        }
        Err("unterminated JSON string".into())
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .s
            .get(self.i..self.i + 4)
            .ok_or("truncated \\u escape")?;
        self.i += 4;
        let t = std::str::from_utf8(slice).map_err(|_| "bad \\u escape")?;
        u16::from_str_radix(t, 16).map_err(|_| "bad \\u hex".into())
    }

    fn number(&mut self) -> Result<i64, String> {
        self.ws();
        let start = self.i;
        if self.s.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self
            .s
            .get(self.i)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            self.i += 1;
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).map_err(|_| "bad number")?;
        if text.contains(['.', 'e', 'E']) {
            return Err(format!("external fact number must be an integer: `{text}`"));
        }
        text.parse::<i64>()
            .map_err(|_| format!("invalid integer `{text}`"))
    }

    fn val(&mut self) -> Result<Val, String> {
        match self.peek() {
            Some(b'"') => self.string().map(Val::Str),
            Some(b'[') => {
                self.i += 1;
                let mut xs = vec![];
                if self.eat(b']') {
                    return Ok(Val::Arr(xs));
                }
                loop {
                    xs.push(self.val()?);
                    if self.eat(b']') {
                        return Ok(Val::Arr(xs));
                    }
                    if !self.eat(b',') {
                        return Err("expected ',' or ']'".into());
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut map = BTreeMap::new();
                if self.eat(b'}') {
                    return Ok(Val::Obj(map));
                }
                loop {
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return Err("expected ':'".into());
                    }
                    map.insert(k, self.val()?);
                    if self.eat(b'}') {
                        return Ok(Val::Obj(map));
                    }
                    if !self.eat(b',') {
                        return Err("expected ',' or '}'".into());
                    }
                }
            }
            Some(b't') if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Val::Bool(true))
            }
            Some(b'f') if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Val::Bool(false))
            }
            Some(b'n') if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Val::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.number().map(Val::Int),
            _ => Err("expected JSON value".into()),
        }
    }
}

pub fn parse_json(text: &str) -> Result<Val, String> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
    };
    let v = p.val()?;
    p.ws();
    if p.i != p.s.len() {
        return Err("trailing characters in JSON".into());
    }
    Ok(v)
}

fn render_arg(v: &Val) -> Result<String, String> {
    match v {
        Val::Int(n) => {
            i32::try_from(*n)
                .map_err(|_| format!("external fact integer {n} out of 32-bit range"))?;
            Ok(n.to_string())
        }
        Val::Bool(b) => Ok(if *b { "1" } else { "0" }.into()),
        Val::Null => Ok("none".into()),
        Val::Str(s) => {
            if s.contains('\0') {
                return Err("external fact string contains NUL".into());
            }
            Ok(q(s))
        }
        Val::Arr(_) | Val::Obj(_) => Err("external fact arguments must be scalar".into()),
    }
}

fn head_commit(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["-C", &root.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .ok()?;
    out.status
        .success()
        .then_some(())
        .and_then(|()| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub struct Loaded {
    pub facts: Vec<String>,
    pub provided: Vec<String>,
    pub warnings: Vec<String>,
}

pub type Parsed = (Vec<String>, Vec<String>, Option<String>);

fn parse_provides(
    label: &str,
    line_no: usize,
    prov: &Val,
    declared: &BTreeMap<String, usize>,
    preds: &mut Vec<String>,
) -> Result<(), String> {
    let names: Vec<&str> = match prov {
        Val::Str(p) => vec![p.as_str()],
        Val::Arr(xs) => xs
            .iter()
            .map(|x| match x {
                Val::Str(p) => Ok(p.as_str()),
                _ => Err(format!(
                    "{label}:{line_no}: \"provides\" entries must be strings"
                )),
            })
            .collect::<Result<_, _>>()?,
        _ => {
            return Err(format!(
                "{label}:{line_no}: \"provides\" must be a string or array of strings"
            ));
        }
    };
    for p in names {
        if !declared.contains_key(p) {
            return Err(format!(
                "{label}:{line_no}: undeclared external predicate `{p}`"
            ));
        }
        if !preds.iter().any(|x| x == p) {
            preds.push(p.to_string());
        }
    }
    Ok(())
}

pub fn load_jsonl(
    label: &str,
    text: &str,
    head: Option<&str>,
    declared: &BTreeMap<String, usize>,
) -> Result<Parsed, String> {
    let mut mine = vec![];
    let mut preds = vec![];
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Val::Obj(map) = parse_json(trimmed).map_err(|e| format!("{label}:{}: {e}", idx + 1))?
        else {
            return Err(format!("{label}:{}: expected JSON object", idx + 1));
        };
        if let Some(Val::Str(commit)) = map.get("commit") {
            let valid_commit = !commit.is_empty()
                && commit.len() >= 7
                && commit.bytes().all(|b| b.is_ascii_hexdigit());
            let matches = valid_commit
                && head.is_some_and(|h| h.starts_with(commit) || commit.starts_with(h));
            if !matches {
                return Ok((
                    vec![],
                    vec![],
                    Some(format!(
                        "{label}: external facts are for commit {commit}, HEAD is {}",
                        head.unwrap_or("unknown")
                    )),
                ));
            }
            continue;
        }
        if let Some(prov) = map.get("provides") {
            parse_provides(label, idx + 1, prov, declared, &mut preds)?;
            continue;
        }
        let Some(Val::Str(pred)) = map.get("fact") else {
            return Err(format!(
                "{label}:{}: missing \"fact\", \"provides\", or \"commit\"",
                idx + 1
            ));
        };
        let Some(Val::Arr(args)) = map.get("args") else {
            return Err(format!("{label}:{}: missing \"args\" array", idx + 1));
        };
        let Some(&want) = declared.get(pred) else {
            return Err(format!(
                "{label}:{}: undeclared external predicate `{pred}/{}`",
                idx + 1,
                args.len()
            ));
        };
        if args.len() != want {
            return Err(format!(
                "{label}:{}: `{pred}` expects {want} arguments, got {}",
                idx + 1,
                args.len()
            ));
        }
        let rendered: Vec<String> = args
            .iter()
            .map(render_arg)
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{label}:{}: {e}", idx + 1))?;
        mine.push(if rendered.is_empty() {
            pred.clone()
        } else {
            format!("{pred}({})", rendered.join(","))
        });
        if !preds.contains(pred) {
            preds.push(pred.clone());
        }
    }
    Ok((mine, preds, None))
}

/// Read JSONL external fact files, checking each against `declared` and optional `commit`.
pub fn load_files(
    root: &Path,
    paths: &[std::path::PathBuf],
    declared: &BTreeMap<String, usize>,
) -> Result<Loaded, String> {
    let head = head_commit(root);
    let mut out = Loaded {
        facts: vec![],
        provided: vec![],
        warnings: vec![],
    };
    for path in paths {
        let label = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| format!("{label}: {e}"))?;
        let (mine, preds, warn) = load_jsonl(&label, &text, head.as_deref(), declared)?;
        if let Some(w) = warn {
            out.warnings.push(w);
        } else {
            out.facts.extend(mine);
            out.provided.extend(preds);
        }
    }
    Ok(out)
}
