//! Rows of several relations as bytes, terms included, so that one engine's results can be
//! kept on disk or handed to another. The relations and their sizes come first, so a reader
//! can take the ones it wants. Reading never trusts the bytes: anything malformed is None.

use crate::eval::Engine;
use crate::store::{Id, Term, Terms};
use grasp_bytes::{Reader, Writer};
use rustc_hash::{FxHashMap, FxHasher};
use std::hash::{Hash, Hasher};

/// A number that follows from what a term says, not from its id, so that engines can compare
/// terms they have not exchanged. `held` gives it for the terms this one holds.
fn digest(k: Term, held: &mut dyn FnMut(Id) -> u32) -> u32 {
    let mut h = FxHasher::default();
    match k {
        Term::Fun(f, xs) => {
            f.hash(&mut h);
            xs.iter().for_each(|&x| h.write_u32(held(x)));
        }
        Term::At(p, line, site) => (held(p), line, site).hash(&mut h),
        k => k.hash(&mut h),
    }
    (h.finish() >> 32) as u32
}

/// Digests of an engine's terms.
#[derive(Default)]
pub(crate) struct Digests(FxHashMap<Id, u32>);

impl Digests {
    fn get(&mut self, id: Id, terms: &Terms) -> u32 {
        if let Some(&d) = self.0.get(&id) {
            return d;
        }
        let d = digest(terms.get(id), &mut |x| self.get(x, terms));
        self.0.insert(id, d);
        d
    }

    /// The set of `ids`' digests.
    pub fn set(&mut self, ids: impl ExactSizeIterator<Item = Id>, terms: &Terms) -> Set {
        let bits = (ids.len() * 16).next_power_of_two().max(64);
        let mut words = vec![0; bits / 64];
        for id in ids {
            let bit = self.get(id, terms) as usize & (bits - 1);
            words[bit / 64] |= 1u64 << (bit % 64);
        }
        Set(words)
    }
}

/// Digests, few others among them.
pub(crate) struct Set(Vec<u64>);

impl Set {
    fn may_hold(&self, digest: u32) -> bool {
        let bit = digest as usize & (self.0.len() * 64 - 1);
        self.0[bit / 64] >> (bit % 64) & 1 != 0
    }
}

/// The rows of `exports` past the first `skip[rel]` of each relation.
pub(crate) fn encode(e: &Engine, exports: &[usize], skip: &[u32]) -> Vec<u8> {
    let (mut head, mut rows, mut n) = (Writer::default(), vec![], 0);
    let mut t = Table {
        terms: &e.terms,
        ids: FxHashMap::default(),
        digests: vec![],
        out: Writer::default(),
    };
    for (i, &rel) in exports.iter().enumerate() {
        let r = &e.rels[rel];
        let from = skip.get(rel).copied().unwrap_or(0);
        if r.slots() == from {
            continue;
        }
        let mut part = Writer::default();
        for row in from..r.slots() {
            for &id in r.row(row) {
                part.num(t.id(id).into());
            }
        }
        let part = part.done();
        head.num(i as u64);
        head.num(u64::from(r.slots() - from));
        head.num(part.len() as u64);
        rows.extend(part);
        n += 1;
    }
    if n == 0 {
        return vec![];
    }
    let mut out = Writer::default();
    out.num(n);
    out.raw(&head.done());
    out.num(t.ids.len() as u64);
    for d in &t.digests {
        out.raw(&d.to_le_bytes());
    }
    out.bytes(&t.out.done());
    out.raw(&rows);
    out.done()
}

struct Table<'a> {
    terms: &'a Terms,
    ids: FxHashMap<Id, u32>,
    digests: Vec<u32>,
    out: Writer,
}

impl Table<'_> {
    /// `id`'s number in this table, written out on first use, after the terms it holds.
    fn id(&mut self, id: Id) -> u32 {
        if let Some(&n) = self.ids.get(&id) {
            return n;
        }
        match self.terms.get(id) {
            Term::Inf => self.out.byte(0),
            Term::Sup => self.out.byte(1),
            Term::Int(n) => {
                self.out.byte(2);
                self.out.int(n);
            }
            Term::Const(s) => {
                self.out.byte(3);
                self.out.str(s);
            }
            Term::Str(s) => {
                self.out.byte(4);
                self.out.str(s);
            }
            Term::At(p, line, site) => {
                let p = self.id(p);
                self.out.byte(5);
                self.out.num(p.into());
                self.out.num(line.into());
                self.out.num(site.into());
            }
            Term::Fun(f, xs) => {
                let xs: Vec<u32> = xs.iter().map(|&x| self.id(x)).collect();
                self.out.byte(6);
                self.out.str(f);
                self.out.num(xs.len() as u64);
                xs.iter().for_each(|&x| self.out.num(x.into()));
            }
        }
        let held = |x: Id| self.digests[self.ids[&x] as usize];
        self.digests.push(digest(self.terms.get(id), &mut { held }));
        let n = self.ids.len() as u32;
        self.ids.insert(id, n);
        n
    }
}

/// One relation's rows: its number among the exports, how many, and their bytes.
pub(crate) struct Segment<'a> {
    pub export: usize,
    pub rows: u64,
    pub bytes: Reader<'a>,
}

/// What `encode` wrote.
pub(crate) struct Blob<'a> {
    pub segments: Vec<Segment<'a>>,
    count: usize,
    digests: &'a [u8],
    terms: &'a [u8],
}

impl<'a> Blob<'a> {
    pub fn read(bytes: &'a [u8]) -> Option<Blob<'a>> {
        let mut r = Reader::new(bytes);
        if r.at_end() {
            return Some(Blob {
                segments: vec![],
                count: 0,
                digests: &[],
                terms: &[],
            });
        }
        let mut heads = vec![];
        for _ in 0..r.count()? {
            let export = usize::try_from(r.num()?).ok()?;
            heads.push((export, r.num()?, usize::try_from(r.num()?).ok()?));
        }
        let count = r.count()?;
        let (digests, terms) = (r.raw(count.checked_mul(4)?)?, r.bytes()?);
        let segments = heads.into_iter().map(|(export, rows, len)| {
            let bytes = Reader::new(r.raw(len)?);
            Some(Segment {
                export,
                rows,
                bytes,
            })
        });
        let segments = segments.collect::<Option<_>>()?;
        (r.at_end() && count <= terms.len()).then_some(Blob {
            segments,
            count,
            digests,
            terms,
        })
    }

    /// Whether the `n`-th term can be in `set`: one that is always can.
    pub fn may_be_in(&self, n: u32, set: &Set) -> Option<bool> {
        let at = (n as usize).checked_mul(4)?;
        let d = self.digests.get(at..at.checked_add(4)?)?;
        Some(set.may_hold(u32::from_le_bytes(d.try_into().ok()?)))
    }
}

/// Not looked up yet, and looked up but in no term table.
const UNKNOWN: Id = Id::MAX;
const ABSENT: Id = Id::MAX - 1;

/// Marks ids that are not from the engine's terms but from those `Lookup::intern` adds to.
const FRESH: Id = 1 << 31;

/// Add `new` to `terms`. Gives where each ended up, for `settled`.
pub(crate) fn adopt(terms: &mut Terms, new: &Terms) -> Option<Vec<Id>> {
    let mut ids: Vec<Id> = Vec::with_capacity(new.len());
    let mut args = vec![];
    for i in 0..new.len() {
        let id = match new.get(u32::try_from(i).ok()?) {
            Term::At(path, line, site) => terms.intern(Term::At(settled(path, &ids)?, line, site)),
            Term::Fun(f, xs) => {
                args.clear();
                for &x in xs {
                    args.push(settled(x, &ids)?);
                }
                terms.intern(Term::Fun(f, &args))
            }
            k => terms.intern(k),
        };
        ids.push(id);
    }
    Some(ids)
}

/// The engine's id for one that `Lookup::intern` gave.
pub(crate) fn settled(id: Id, adopted: &[Id]) -> Option<Id> {
    match id & FRESH {
        0 => Some(id),
        _ => adopted.get((id & !FRESH) as usize).copied(),
    }
}

/// A blob's terms, each found among an engine's when something asks for it.
#[derive(Default)]
pub(crate) struct Lookup {
    /// Where each term starts.
    starts: Vec<u32>,
    ids: Vec<Id>,
}

impl Lookup {
    /// Start on another blob.
    pub fn open(&mut self, blob: &Blob) -> Option<()> {
        self.starts.clear();
        self.ids.clear();
        self.ids.resize(blob.count, UNKNOWN);
        let mut r = Reader::new(blob.terms);
        for _ in 0..blob.count {
            let at = blob.terms.len() - r.left();
            self.starts.push(u32::try_from(at).ok()?);
            match r.byte()? {
                0 | 1 => {}
                2 => drop(r.num()?),
                3 | 4 => drop(r.bytes()?),
                5 => {
                    r.num()?;
                    r.num()?;
                    r.num()?;
                }
                6 => {
                    r.bytes()?;
                    for _ in 0..r.count()? {
                        r.num()?;
                    }
                }
                _ => return None,
            }
        }
        r.at_end().then_some(())
    }

    /// The id in `terms` of the blob's `n`-th term, or `Some(None)` when it is not there.
    pub fn find(&mut self, blob: &Blob, n: u32, terms: &Terms) -> Option<Option<Id>> {
        if self.ids.get(n as usize) == Some(&ABSENT) {
            return Some(None);
        }
        self.get(blob, n.into(), &mut |k| terms.find_as_is(k))
    }

    /// The same, adding the term to `new` if it is missing.
    pub fn intern(&mut self, blob: &Blob, n: u32, terms: &Terms, new: &mut Terms) -> Option<Id> {
        self.get(blob, n.into(), &mut |k| {
            Some(match terms.find_as_is(k) {
                Some(id) => id,
                None => new.intern_as_is(k) | FRESH,
            })
        })?
    }

    fn get(
        &mut self,
        blob: &Blob,
        n: u64,
        ask: &mut dyn FnMut(Term) -> Option<Id>,
    ) -> Option<Option<Id>> {
        let i = usize::try_from(n).ok()?;
        match *self.ids.get(i)? {
            UNKNOWN | ABSENT => {}
            id => return Some(Some(id)),
        }
        let mut r = Reader::new(blob.terms.get(*self.starts.get(i)? as usize..)?);
        // A term holds earlier ones only.
        let mut held = |me: &mut Self, m: u64| match m < n {
            true => me.get(blob, m, ask),
            false => None,
        };
        let id = match r.byte()? {
            0 => ask(Term::Inf),
            1 => ask(Term::Sup),
            2 => ask(Term::Int(r.int()?)),
            3 => ask(Term::Const(r.str()?)),
            4 => ask(Term::Str(r.str()?)),
            5 => {
                let path = held(self, r.num()?)?;
                let line = u32::try_from(r.num()?).ok()?;
                let site = u32::try_from(r.num()?).ok()?;
                path.and_then(|p| ask(Term::At(p, line, site)))
            }
            6 => {
                let f = r.str()?;
                let mut xs = vec![];
                for _ in 0..r.count()? {
                    xs.push(held(self, r.num()?)?);
                }
                let xs: Option<Vec<Id>> = xs.into_iter().collect();
                xs.and_then(|xs| ask(Term::Fun(f, &xs)))
            }
            _ => return None,
        };
        self.ids[i] = id.unwrap_or(ABSENT);
        Some(id)
    }
}
