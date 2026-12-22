//! Names as numbers: the names of one file, and maps and sets of them.

use crate::pack::{Numbering, Pack, Packer, Unpack, Unpacker, pack, pack_named};
use crate::pack::{unpack, unpack_with};
use crate::{Binding, Ir, Name, Scope, ScopeKind};
use hashbrown::HashTable;
use rustc_hash::{FxHashMap, FxHasher};
use std::hash::Hasher;
use std::ops::Index;

/// A name by its number in a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sym(pub u32);

/// A name's hash, which files' links are looked up by.
pub fn name_hash(name: &str) -> u64 {
    let mut h = FxHasher::default();
    h.write(name.as_bytes());
    h.finish()
}

/// Each name of a file once, numbered as they are met.
#[derive(Default)]
pub struct Names {
    text: String,
    /// Where each name ends in the text, and its hash.
    names: Vec<(u32, u64)>,
    table: HashTable<Sym>,
}

impl Names {
    pub fn get(&mut self, name: &str) -> Sym {
        self.text.push_str(name);
        self.number(self.text.len() - name.len())
    }

    /// The name `a`, `sep` and `b` make together.
    pub fn join(&mut self, a: Sym, sep: char, b: &str) -> Sym {
        let (from, a) = (self.text.len(), self.range(a));
        self.text.extend_from_within(a);
        self.text.push(sep);
        self.text.push_str(b);
        self.number(from)
    }

    /// The same for a name that has a number.
    pub fn joined(&mut self, a: Sym, sep: char, b: Sym) -> Sym {
        let (from, a, b) = (self.text.len(), self.range(a), self.range(b));
        self.text.extend_from_within(a);
        self.text.push(sep);
        self.text.extend_from_within(b);
        self.number(from)
    }

    /// What comes before the last `sep` of a name, or nothing, and what comes after it.
    pub fn cut(&mut self, s: Sym, sep: char) -> (Sym, Sym) {
        self.parts(s, sep).unwrap_or_else(|| (self.get(""), s))
    }

    /// The same for a name with a `sep` in it.
    pub fn parts(&mut self, s: Sym, sep: char) -> Option<(Sym, Sym)> {
        let whole = self.range(s);
        let at = whole.start + self.text[whole.clone()].rfind(sep)?;
        let mut part = |part| {
            let from = self.text.len();
            self.text.extend_from_within(part);
            self.number(from)
        };
        Some((part(whole.start..at), part(at + sep.len_utf8()..whole.end)))
    }

    fn range(&self, s: Sym) -> std::ops::Range<usize> {
        let i = s.0 as usize;
        let start = i.checked_sub(1).map_or(0, |i| self.names[i].0 as usize);
        start..self.names[i].0 as usize
    }

    /// Number the text from `from` on, dropping it again if it is known.
    fn number(&mut self, from: usize) -> Sym {
        let hash = name_hash(&self.text[from..]);
        let known = |&s: &Sym| {
            self.names[s.0 as usize].1 == hash && self.text[self.range(s)] == self.text[from..]
        };
        if let Some(&s) = self.table.find(hash, known) {
            self.text.truncate(from);
            return s;
        }
        let s = Sym(self.names.len() as u32);
        self.names.push((self.text.len() as u32, hash));
        let names = &self.names;
        self.table.insert_unique(hash, s, |s| names[s.0 as usize].1);
        s
    }

    pub fn hash(&self, s: Sym) -> u64 {
        self.names[s.0 as usize].1
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

impl Index<Sym> for Names {
    type Output = str;

    fn index(&self, s: Sym) -> &str {
        &self.text[self.range(s)]
    }
}

impl Numbering for Names {
    fn number(&mut self, name: &str) -> Sym {
        self.get(name)
    }
}

/// One file's IR as an extractor makes it: with its names in a table.
pub struct Numbered {
    pub ir: Ir<Sym>,
    pub names: Names,
}

impl Numbered {
    /// The IR of a file that does not parse, or that nothing is asked of.
    pub fn empty(path: &str, module: &str, lang: &'static str, error: Option<String>) -> Self {
        let mut names = Names::default();
        let ir = Ir {
            path: path.into(),
            module: names.get(module),
            error,
            lang,
            ..Default::default()
        };
        Numbered { ir, names }
    }

    /// Counts the names of parameters among the names of the file, which rules can ask the
    /// words of.
    pub fn name_params(&mut self) {
        for (_, f) in &self.ir.funcs {
            self.ir.names.extend(f.params.iter().map(|p| p.name));
        }
    }

    pub fn of(ir: &Ir) -> Numbered {
        let mut names = Names::default();
        let ir = unpack_with(&pack(ir), &mut names).expect("a pack reads back");
        Numbered { ir, names }
    }

    /// The same with its names as text.
    pub fn text(&self) -> Ir {
        unpack(&pack_named(&self.ir, &self.names)).expect("a pack reads back")
    }
}

impl Ir<Sym> {
    /// Make sure there is a scope of this name.
    pub fn new_scope(&mut self, name: Sym, kind: ScopeKind, parent: Option<Sym>) {
        self.scopes.or_insert_with(name, || Scope {
            kind,
            parent,
            names: Named::default(),
        });
    }

    /// Bind a name in a scope, when there is such a scope.
    pub fn bind(&mut self, scope: Sym, name: Sym, to: Binding<Sym>) {
        if let Some(s) = self.scopes.get_mut(scope) {
            s.names.or_insert_with(name, Vec::new).push(to);
        }
    }
}

/// Values by name, in the order they were added.
#[derive(Clone, Debug, PartialEq)]
pub struct Named<V> {
    items: Vec<(Sym, V)>,
    /// Where each name is, once there are enough for that to pay.
    at: FxHashMap<Sym, u32>,
}

impl<V> Default for Named<V> {
    fn default() -> Self {
        Named {
            items: vec![],
            at: FxHashMap::default(),
        }
    }
}

impl<V> Named<V> {
    const FEW: usize = 8;

    fn find(&self, name: Sym) -> Option<usize> {
        if self.at.is_empty() {
            return self.items.iter().position(|(n, _)| *n == name);
        }
        self.at.get(&name).map(|&i| i as usize)
    }

    pub fn get(&self, name: Sym) -> Option<&V> {
        self.find(name).map(|i| &self.items[i].1)
    }

    pub fn get_mut(&mut self, name: Sym) -> Option<&mut V> {
        self.find(name).map(|i| &mut self.items[i].1)
    }

    pub fn or_insert_with(&mut self, name: Sym, make: impl FnOnce() -> V) -> &mut V {
        let i = self.find(name).unwrap_or_else(|| {
            let i = self.items.len();
            self.items.push((name, make()));
            if self.items.len() > Self::FEW {
                if self.at.is_empty() {
                    let all = self.items.iter().enumerate();
                    self.at = all.map(|(i, (n, _))| (*n, i as u32)).collect();
                }
                self.at.insert(name, i as u32);
            }
            i
        });
        &mut self.items[i].1
    }

    /// Set a name's value, replacing the one it has.
    pub fn insert(&mut self, name: Sym, value: V) {
        let mut value = Some(value);
        let slot = self.or_insert_with(name, || value.take().expect("a value to add"));
        if let Some(v) = value {
            *slot = v;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn has(&self, name: Sym) -> bool {
        self.find(name).is_some()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, (Sym, V)> {
        self.items.iter()
    }

    pub fn keys(&self) -> impl Iterator<Item = Sym> {
        self.items.iter().map(|(n, _)| *n)
    }
}

impl<'a, V> IntoIterator for &'a Named<V> {
    type Item = &'a (Sym, V);
    type IntoIter = std::slice::Iter<'a, (Sym, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<V: Pack> Pack for Named<V> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        self.items.put(p);
    }
}

impl<V: Unpack> Unpack for Named<V> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(Named {
            items: Unpack::get(u)?,
            at: FxHashMap::default(),
        })
    }
}

/// A set of names, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameSet {
    list: Vec<Sym>,
    /// A bit by number.
    seen: Vec<u64>,
}

impl NameSet {
    /// Add a name; whether it was not there.
    pub fn insert(&mut self, name: Sym) -> bool {
        let (word, bit) = (name.0 as usize / 64, 1u64 << (name.0 % 64));
        if word >= self.seen.len() {
            self.seen.resize(word + 1, 0);
        }
        let new = self.seen[word] & bit == 0;
        if new {
            self.seen[word] |= bit;
            self.list.push(name);
        }
        new
    }

    pub fn iter(&self) -> impl Iterator<Item = Sym> {
        self.list.iter().copied()
    }
}

impl Extend<Sym> for NameSet {
    fn extend<T: IntoIterator<Item = Sym>>(&mut self, names: T) {
        for n in names {
            self.insert(n);
        }
    }
}

impl Pack for NameSet {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        self.list.put(p);
    }
}

impl Unpack for NameSet {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let mut out = NameSet::default();
        out.extend(Vec::get(u)?);
        Some(out)
    }
}

impl Name for Sym {
    type Map<V: Pack + Unpack> = Named<V>;
    type Set = NameSet;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_one_number() {
        let mut n = Names::default();
        let (empty, a, b) = (n.get(""), n.get("a"), n.get("b"));
        let ab = n.join(a, '.', "b");
        assert_eq!([&n[empty], &n[a], &n[b], &n[ab]], ["", "a", "b", "a.b"]);
        assert_eq!(
            (n.joined(a, '.', b), n.get("a.b"), n.get("")),
            (ab, ab, empty)
        );
        assert_eq!((n.len(), n.hash(ab)), (4, name_hash("a.b")));
        assert_eq!((n.cut(ab, '.'), n.cut(b, '.')), ((a, b), (empty, b)));
        assert_eq!((n.parts(ab, '.'), n.parts(b, '.')), (Some((a, b)), None));
    }

    #[test]
    fn named_values_are_found_however_many() {
        let mut m = Named::default();
        for i in 0..40 {
            m.insert(Sym(i * 3), i);
            m.insert(Sym(i * 3), i + 1);
            *m.or_insert_with(Sym(i * 3), || 0) += 1;
            assert!((0..=i).all(|j| m.get(Sym(j * 3)) == Some(&(j + 2))));
            assert_eq!((m.get(Sym(i * 3 + 1)), m.len()), (None, i as usize + 1));
        }
        assert!(m.keys().eq((0..40).map(|i| Sym(i * 3))));
    }

    #[test]
    fn a_set_keeps_the_order_names_came_in() {
        let mut s = NameSet::default();
        s.extend([5, 200, 5, 0, 200].map(Sym));
        assert!(s.iter().eq([5, 200, 0].map(Sym)));
        assert!(!s.insert(Sym(0)) && s.insert(Sym(64)));
    }
}
