//! The IR as bytes: what a worker hands over, and what is kept between runs. Each string of a
//! pack is written once. Reading damaged bytes gives None.

use crate::{Names, Sym};
use grasp_bytes::{Reader, Writer};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

mod ir;

/// Something that can be written to a pack.
pub trait Pack {
    fn put<'a>(&'a self, p: &mut Packer<'a>);
}

/// Something that can be read back from one.
pub trait Unpack: Sized {
    fn get(u: &mut Unpacker) -> Option<Self>;
}

/// Writes packs of things that outlive it, so that no text is copied to know it again.
#[derive(Default)]
pub struct Packer<'a> {
    ids: FxHashMap<&'a str, u32>,
    /// What numbered names stand for, and one more than their place among the strings.
    names: Option<&'a Names>,
    places: Vec<u32>,
    used: Vec<Sym>,
    strings: Writer,
    out: Writer,
}

impl<'a> Packer<'a> {
    /// For things whose names are numbered in `names`.
    pub fn with(names: &'a Names) -> Self {
        Packer {
            names: Some(names),
            places: vec![0; names.len()],
            ..Packer::default()
        }
    }

    fn name(&mut self, s: Sym) {
        let next = self.len();
        let place = &mut self.places[s.0 as usize];
        if *place == 0 {
            *place = next + 1;
            self.used.push(s);
            self.strings.str(self.names.map_or("", |n| &n[s]));
        }
        self.out.num(u64::from(*place) - 1);
    }

    /// How many strings there are.
    fn len(&self) -> u32 {
        (self.ids.len() + self.used.len()) as u32
    }

    pub fn text(&mut self, s: &'a str) {
        let next = self.len();
        let n = *self.ids.entry(s).or_insert_with(|| {
            self.strings.str(s);
            next
        });
        self.out.num(n.into());
    }

    pub fn flag(&mut self, b: bool) {
        self.out.byte(b.into());
    }

    /// How many items follow.
    pub fn count(&mut self, n: usize) {
        self.out.num(n as u64);
    }

    /// Something that may be missing, as an `Option` of it is written.
    pub fn option<T: Pack>(&mut self, x: Option<&'a T>) {
        self.flag(x.is_some());
        if let Some(x) = x {
            x.put(self);
        }
    }

    /// What was put since the last call, as one pack.
    pub fn take(&mut self) -> Vec<u8> {
        let mut w = Writer::with_capacity(self.strings.len() + self.out.len() + 5);
        w.num(self.len().into());
        w.raw(self.strings.as_bytes());
        w.raw(self.out.as_bytes());
        self.ids.clear();
        for s in self.used.drain(..) {
            self.places[s.0 as usize] = 0;
        }
        self.strings.clear();
        self.out.clear();
        w.done()
    }
}

/// Gives names the numbers a reader knows them by.
pub trait Numbering {
    fn number(&mut self, name: &str) -> Sym;
}

/// For reading what holds names as text only.
struct Unnumbered;

impl Numbering for Unnumbered {
    fn number(&mut self, _: &str) -> Sym {
        Sym::default()
    }
}

/// A string of a pack, with what it was last read as.
struct Text<'a> {
    text: &'a str,
    sym: Option<Sym>,
    word: Option<&'static str>,
}

pub struct Unpacker<'a> {
    strings: Vec<Text<'a>>,
    rest: Reader<'a>,
    names: &'a mut dyn Numbering,
}

impl<'a> Unpacker<'a> {
    pub fn new(bytes: &'a [u8], names: &'a mut dyn Numbering) -> Option<Self> {
        let mut rest = Reader::new(bytes);
        let n = rest.count()?;
        let mut strings = Vec::with_capacity(n);
        for _ in 0..n {
            strings.push(Text {
                text: rest.str()?,
                sym: None,
                word: None,
            });
        }
        Some(Unpacker {
            strings,
            rest,
            names,
        })
    }

    fn slot(&mut self) -> Option<&mut Text<'a>> {
        let n = usize::try_from(self.rest.num()?).ok()?;
        self.strings.get_mut(n)
    }

    pub fn text(&mut self) -> Option<&'a str> {
        self.slot().map(|t| t.text)
    }

    /// How many items follow.
    pub fn count(&mut self) -> Option<usize> {
        self.rest.count()
    }

    /// Whether nothing is left to read.
    pub fn at_end(&self) -> bool {
        self.rest.at_end()
    }
}

/// The first string of a pack.
pub fn first_text(bytes: &[u8]) -> Option<&str> {
    let mut r = Reader::new(bytes);
    (r.count()? > 0).then(|| r.str())?
}

pub fn pack(x: &impl Pack) -> Vec<u8> {
    let mut p = Packer::default();
    x.put(&mut p);
    p.take()
}

/// The same for something whose names are numbered in `names`.
pub fn pack_named(x: &impl Pack, names: &Names) -> Vec<u8> {
    let mut p = Packer::with(names);
    x.put(&mut p);
    p.take()
}

pub fn unpack<T: Unpack>(bytes: &[u8]) -> Option<T> {
    unpack_with(bytes, &mut Unnumbered)
}

/// The same, with names as `names` numbers them.
pub fn unpack_with<T: Unpack>(bytes: &[u8], names: &mut dyn Numbering) -> Option<T> {
    let mut u = Unpacker::new(bytes, names)?;
    let x = T::get(&mut u)?;
    u.at_end().then_some(x)
}

thread_local! {
    static KNOWN: RefCell<FxHashSet<&'static str>> = RefCell::default();
}

/// Kinds, contexts and the like are a small fixed set of names: each is made to last once.
fn lasting(s: &str) -> Option<&'static str> {
    KNOWN.with_borrow_mut(|known| {
        if let Some(k) = known.get(s) {
            return Some(*k);
        }
        // Only damaged bytes hold more.
        if known.len() > 1000 || s.len() > 100 {
            return None;
        }
        let k: &'static str = Box::leak(s.into());
        known.insert(k);
        Some(k)
    })
}

impl Pack for &'static str {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.text(self);
    }
}

impl Unpack for &'static str {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let t = u.slot()?;
        if t.word.is_none() {
            t.word = Some(lasting(t.text)?);
        }
        t.word
    }
}

impl Pack for String {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.text(self);
    }
}

impl Unpack for String {
    fn get(u: &mut Unpacker) -> Option<Self> {
        u.text().map(String::from)
    }
}

impl Pack for Sym {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.name(*self);
    }
}

impl Unpack for Sym {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let n = usize::try_from(u.rest.num()?).ok()?;
        let t = u.strings.get_mut(n)?;
        Some(*t.sym.get_or_insert_with(|| u.names.number(t.text)))
    }
}

macro_rules! numbers {
    ($($t:ty)+) => {$(
        impl Pack for $t {
            fn put<'a>(&'a self, p: &mut Packer<'a>) {
                p.out.num(*self as u64);
            }
        }
        impl Unpack for $t {
            fn get(u: &mut Unpacker) -> Option<Self> {
                <$t>::try_from(u.rest.num()?).ok()
            }
        }
    )+};
}
numbers! { u32 usize }

impl Pack for bool {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.flag(*self);
    }
}

impl Unpack for bool {
    fn get(u: &mut Unpacker) -> Option<Self> {
        u.rest.byte().map(|b| b != 0)
    }
}

impl<T: Pack> Pack for Option<T> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.option(self.as_ref());
    }
}

impl<T: Unpack> Unpack for Option<T> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(match bool::get(u)? {
            true => Some(T::get(u)?),
            false => None,
        })
    }
}

impl<T: Pack> Pack for Box<T> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        (**self).put(p);
    }
}

impl<T: Unpack> Unpack for Box<T> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        T::get(u).map(Box::new)
    }
}

fn put_all<'a, T: Pack + 'a>(xs: impl ExactSizeIterator<Item = &'a T>, p: &mut Packer<'a>) {
    p.count(xs.len());
    xs.for_each(|x| x.put(p));
}

impl<T: Pack> Pack for Vec<T> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        put_all(self.iter(), p);
    }
}

impl<T: Unpack> Unpack for Vec<T> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let n = u.rest.count()?;
        let mut out = Vec::with_capacity(n.min(CAUTIOUS));
        for _ in 0..n {
            out.push(T::get(u)?);
        }
        Some(out)
    }
}

/// Room made for a list before its items are read. Its length can be damaged, and items are
/// larger in memory than the bytes that vouch for them.
const CAUTIOUS: usize = 1024;

impl<T: Pack + Ord> Pack for BTreeSet<T> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        put_all(self.iter(), p);
    }
}

impl<T: Unpack + Ord> Unpack for BTreeSet<T> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Vec::get(u).map(BTreeSet::from_iter)
    }
}

impl<K: Pack + Ord, V: Pack> Pack for BTreeMap<K, V> {
    fn put<'a>(&'a self, p: &mut Packer<'a>) {
        p.count(self.len());
        for (k, v) in self {
            k.put(p);
            v.put(p);
        }
    }
}

impl<K: Unpack + Ord, V: Unpack> Unpack for BTreeMap<K, V> {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Vec::<(K, V)>::get(u).map(BTreeMap::from_iter)
    }
}

macro_rules! tuples {
    ($(($($t:ident $i:tt),+))+) => {$(
        impl<$($t: Pack),+> Pack for ($($t,)+) {
            fn put<'a>(&'a self, p: &mut Packer<'a>) { $(self.$i.put(p);)+ }
        }
        impl<$($t: Unpack),+> Unpack for ($($t,)+) {
            fn get(u: &mut Unpacker) -> Option<Self> { Some(($($t::get(u)?,)+)) }
        }
    )+};
}
tuples! { (A 0, B 1) (A 0, B 1, C 2) (A 0, B 1, C 2, D 3) }
