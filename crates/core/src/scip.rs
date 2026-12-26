//! Minimal pure-Rust decoder for SCIP (`.scip` protobuf) indexes.
//!
//! Only the fields needed for code intelligence facts are decoded:
//! `Index.documents` (2) -> `Document.{relative_path (1), occurrences (2)}` ->
//! `Occurrence.{range (1), symbol (2), symbol_roles (3)}`.
//! All other fields are skipped by wire type.

use std::path::Path;

/// Role bit from `scip.SymbolRole.Definition`.
pub const ROLE_DEFINITION: i64 = 1;
/// Role bit from `scip.SymbolRole.Import`.
pub const ROLE_IMPORT: i64 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub path: String,
    /// 1-indexed source line.
    pub line: u32,
    pub symbol: String,
    pub roles: i64,
}

impl Occurrence {
    pub fn is_def(&self) -> bool {
        self.roles & ROLE_DEFINITION != 0
    }

    pub fn is_import(&self) -> bool {
        self.roles & ROLE_IMPORT != 0
    }
}

struct Wire<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Wire<'a> {
    fn varint(&mut self) -> Result<u64, String> {
        let (mut out, mut shift) = (0u64, 0u32);
        loop {
            let byte = *self.b.get(self.i).ok_or("truncated varint")?;
            self.i += 1;
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift >= 64 {
                return Err("varint overflow".into());
            }
        }
    }

    fn tag(&mut self) -> Result<Option<(u64, u64)>, String> {
        if self.i >= self.b.len() {
            return Ok(None);
        }
        let v = self.varint()?;
        Ok(Some((v >> 3, v & 7)))
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = usize::try_from(self.varint()?).map_err(|_| "length overflow")?;
        let end = self.i.checked_add(len).ok_or("length overflow")?;
        let slice = self.b.get(self.i..end).ok_or("truncated field")?;
        self.i = end;
        Ok(slice)
    }

    fn skip(&mut self, wire: u64) -> Result<(), String> {
        match wire {
            0 => {
                let _ = self.varint()?;
            }
            1 => {
                self.i = self.i.checked_add(8).ok_or("skip overflow")?;
            }
            2 => {
                let _ = self.bytes()?;
            }
            5 => {
                self.i = self.i.checked_add(4).ok_or("skip overflow")?;
            }
            w => return Err(format!("unsupported protobuf wire type {w}")),
        }
        if self.i > self.b.len() {
            return Err("truncated protobuf message".into());
        }
        Ok(())
    }
}

fn decode_occurrence(buf: &[u8], path: &str) -> Result<Occurrence, String> {
    let mut w = Wire { b: buf, i: 0 };
    let (mut line, mut symbol, mut roles) = (0u32, String::new(), 0i64);
    let mut have_line = false;
    while let Some((field, wt)) = w.tag()? {
        match (field, wt) {
            (1, 2) => {
                let mut packed = Wire {
                    b: w.bytes()?,
                    i: 0,
                };
                if packed.i < packed.b.len() && !have_line {
                    let raw = packed.varint()?;
                    let v = u32::try_from(raw).map_err(|_| "scip line overflow")?;
                    line = v.checked_add(1).ok_or("scip line overflow")?;
                    have_line = true;
                }
            }
            (1, 0) => {
                let raw = w.varint()?;
                if !have_line {
                    let v = u32::try_from(raw).map_err(|_| "scip line overflow")?;
                    line = v.checked_add(1).ok_or("scip line overflow")?;
                    have_line = true;
                }
            }
            (2, 2) => {
                symbol = std::str::from_utf8(w.bytes()?)
                    .map_err(|_| "invalid utf-8 in symbol")?
                    .to_string();
            }
            (3, 0) => {
                roles = w.varint()? as i64;
            }
            (_, wt) => w.skip(wt)?,
        }
    }
    Ok(Occurrence {
        path: path.to_string(),
        line: if have_line { line } else { 1 },
        symbol,
        roles,
    })
}

fn decode_document(buf: &[u8], out: &mut Vec<Occurrence>) -> Result<(), String> {
    let mut w = Wire { b: buf, i: 0 };
    let (mut path, mut raw_occs) = (String::new(), vec![]);
    while let Some((field, wt)) = w.tag()? {
        match (field, wt) {
            (1, 2) => {
                path = std::str::from_utf8(w.bytes()?)
                    .map_err(|_| "invalid utf-8 in relative_path")?
                    .to_string();
            }
            (2, 2) => raw_occs.push(w.bytes()?),
            (_, wt) => w.skip(wt)?,
        }
    }
    for o in raw_occs {
        let occ = decode_occurrence(o, &path)?;
        if !occ.symbol.is_empty() && !occ.symbol.starts_with("local ") {
            out.push(occ);
        }
    }
    Ok(())
}

/// Decode all non-local symbol occurrences from a `.scip` binary payload.
pub fn decode(buf: &[u8]) -> Result<Vec<Occurrence>, String> {
    let mut w = Wire { b: buf, i: 0 };
    let mut out = vec![];
    while let Some((field, wt)) = w.tag()? {
        match (field, wt) {
            (2, 2) => decode_document(w.bytes()?, &mut out)?,
            (_, wt) => w.skip(wt)?,
        }
    }
    out.sort_by(|a, b| {
        (&a.path, a.line, &a.symbol, a.roles).cmp(&(&b.path, b.line, &b.symbol, b.roles))
    });
    Ok(out)
}

pub fn load(path: &Path) -> Result<Vec<Occurrence>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match decode(&bytes) {
        Ok(occs) if occs.is_empty() => {
            Err(format!("{}: there are no symbols in it", path.display()))
        }
        done => done.map_err(|e| format!("{}: {e}", path.display())),
    }
}

/// What an index gives facts for.
pub const PREDICATES: [&str; 2] = ["scip_def", "scip_ref"];

/// Convert SCIP occurrences into grasp external JSONL lines for `preds`, some of `PREDICATES`.
pub fn to_jsonl(occs: &[Occurrence], preds: &[&str], commit: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(c) = commit {
        out.push_str(&format!(
            "{{\"commit\": \"{}\"}}\n",
            crate::json::escape_str(c)
        ));
    }
    // An index speaks for them also when it has none of one kind.
    for p in preds {
        out.push_str(&format!("{{\"provides\": \"{p}\"}}\n"));
    }
    for o in occs {
        if o.is_import() {
            continue;
        }
        let pred = PREDICATES[usize::from(!o.is_def())];
        if !preds.contains(&pred) {
            continue;
        }
        out.push_str(&format!(
            "{{\"fact\": \"{pred}\", \"args\": [\"{}\", {}, \"{}\"]}}\n",
            crate::json::escape_str(&o.path),
            o.line,
            crate::json::escape_str(&o.symbol)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn enc_bytes(field: u64, data: &[u8], out: &mut Vec<u8>) {
        enc_varint((field << 3) | 2, out);
        enc_varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }

    #[test]
    fn decodes_scip_document_and_exports_jsonl() {
        let mut occ = vec![];
        enc_bytes(1, &[4, 0, 5], &mut occ);
        enc_bytes(2, b"scip-python python pkg 1.0 foo/bar#run().", &mut occ);
        enc_varint(3 << 3, &mut occ);
        enc_varint(ROLE_DEFINITION as u64, &mut occ);

        let mut doc = vec![];
        enc_bytes(1, b"src/foo/bar.py", &mut doc);
        enc_bytes(2, &occ, &mut doc);

        let mut index = vec![];
        enc_bytes(2, &doc, &mut index);

        let occs = decode(&index).expect("valid scip");
        assert_eq!(occs.len(), 1);
        assert_eq!(occs[0].path, "src/foo/bar.py");
        assert_eq!(occs[0].line, 5);
        assert!(occs[0].is_def());
        let jsonl = to_jsonl(&occs, &PREDICATES, Some("abc123"));
        assert!(jsonl.contains("\"commit\": \"abc123\""));
        assert!(jsonl.contains("\"fact\": \"scip_def\""));
        assert!(jsonl.contains("\"provides\": \"scip_ref\""));
        let jsonl = to_jsonl(&occs, &["scip_ref"], None);
        assert_eq!(jsonl, "{\"provides\": \"scip_ref\"}\n");
    }
}
