//! What each file's facts were read from, small enough to keep between runs: when an input
//! changes, following the graph gives the files to link again.
//!
//! Points are numbered. The first ones are inputs, known by a hash of what was read; the others
//! are shared results, each with the points it was computed from, all numbered below it. One
//! pass in order therefore reaches everything a change can affect.

use crate::memo::Key;
use crate::{Linker, Strings};
use grasp_bytes::{Reader, Writer};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::hash::Hasher;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    /// Inputs by hash, or for a result the points it was computed from.
    points: Vec<Point>,
    /// File -> the points its facts were made from.
    pub files: Vec<(String, Vec<u32>)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Point {
    Input(u64),
    Result(Box<[u32]>),
}

/// Points under construction.
#[derive(Default)]
pub(crate) struct Tracker {
    graph: Graph,
    ids: FxHashMap<Key, u32>,
}

/// An input as every run hashes it: names by their text.
pub(crate) fn input_hash(k: Key, strings: &Strings) -> u64 {
    let mut h = FxHasher::default();
    let (tag, a, b) = match k {
        Key::B(s, n) => (0, s, Some(n)),
        Key::S(s) => (1, s, None),
        Key::F(s) => (2, s, None),
        Key::C(s) => (3, s, None),
        Key::M(s) => (4, s, None),
        Key::Star(s) => (5, s, None),
        k => unreachable!("{k:?} is a result, not an input"),
    };
    h.write_u8(tag);
    h.write_u64(strings.hash(a));
    if let Some(b) = b {
        h.write_u64(strings.hash(b));
    }
    h.finish()
}

impl Tracker {
    fn add(&mut self, k: Key, p: Point) -> u32 {
        let n = self.graph.points.len() as u32;
        self.graph.points.push(p);
        self.ids.insert(k, n);
        n
    }

    fn points(&mut self, reads: impl IntoIterator<Item = Key>, strings: &Strings) -> Vec<u32> {
        let mut out: Vec<u32> = reads
            .into_iter()
            .map(|k| match self.ids.get(&k) {
                Some(&n) => n,
                None => self.add(k, Point::Input(input_hash(k, strings))),
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Record a shared result and what it was computed from.
    pub fn result(&mut self, k: Key, reads: Vec<Key>, strings: &Strings) {
        let points = self.points(reads, strings);
        self.add(k, Point::Result(points.into()));
    }

    pub fn file(&mut self, path: &str, reads: impl IntoIterator<Item = Key>, strings: &Strings) {
        let points = self.points(reads, strings);
        self.graph.files.push((path.to_string(), points));
    }
}

impl Linker {
    /// What the files linked so far were made from.
    pub fn take_graph(&mut self) -> Graph {
        self.graph.take().map(|t| t.graph).unwrap_or_default()
    }
}

impl Graph {
    /// The files whose facts may differ once `changed` inputs do.
    pub fn affected(&self, changed: &FxHashSet<u64>) -> impl Iterator<Item = &str> {
        let mut hit = Vec::with_capacity(self.points.len());
        for p in &self.points {
            let h = match p {
                Point::Input(h) => changed.contains(h),
                Point::Result(from) => from.iter().any(|&i| hit[i as usize]),
            };
            hit.push(h);
        }
        self.files
            .iter()
            .filter(move |(_, from)| from.iter().any(|&i| hit[i as usize]))
            .map(|(p, _)| p.as_str())
    }

    /// Only the files `keep` accepts, and what they were made from.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.files.retain(|(p, _)| keep(p));
        let mut used = vec![false; self.points.len()];
        for (_, from) in &self.files {
            from.iter().for_each(|&i| used[i as usize] = true);
        }
        for i in (0..self.points.len()).rev() {
            if let (true, Point::Result(from)) = (used[i], &self.points[i]) {
                from.iter().for_each(|&j| used[j as usize] = true);
            }
        }
        let mut at = Vec::with_capacity(used.len());
        let mut n = 0;
        for &u in &used {
            at.push(n);
            n += u32::from(u);
        }
        let mut i = 0;
        self.points.retain(|_| {
            i += 1;
            used[i - 1]
        });
        let renumber = |from: &mut [u32]| from.iter_mut().for_each(|x| *x = at[*x as usize]);
        for p in &mut self.points {
            if let Point::Result(from) = p {
                renumber(from);
            }
        }
        self.files.iter_mut().for_each(|(_, from)| renumber(from));
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.write(&mut w);
        w.done()
    }

    fn write(&self, w: &mut Writer) {
        // Sorted, so the distance to the one before is short.
        fn list(w: &mut Writer, xs: &[u32]) {
            w.num(xs.len() as u64);
            let mut last = 0;
            for &x in xs {
                w.num((x - last).into());
                last = x;
            }
        }
        w.num(self.points.len() as u64);
        for p in &self.points {
            match p {
                Point::Input(h) => {
                    w.byte(0);
                    w.fixed(*h);
                }
                Point::Result(from) => {
                    w.byte(1);
                    list(w, from);
                }
            }
        }
        w.num(self.files.len() as u64);
        for (path, from) in &self.files {
            w.str(path);
            list(w, from);
        }
    }

    pub fn read(r: &mut Reader) -> Option<Graph> {
        fn list(r: &mut Reader, below: usize) -> Option<Vec<u32>> {
            let mut last = 0u32;
            (0..r.count()?)
                .map(|_| {
                    last = last.checked_add(u32::try_from(r.num()?).ok()?)?;
                    ((last as usize) < below).then_some(last)
                })
                .collect()
        }
        let n = r.count()?;
        let mut points = Vec::with_capacity(n);
        for i in 0..n {
            points.push(match r.byte()? {
                0 => Point::Input(r.fixed()?),
                1 => Point::Result(list(r, i)?.into()),
                _ => return None,
            });
        }
        let files = (0..r.count()?)
            .map(|_| Some((r.str()?.to_string(), list(r, n)?)))
            .collect::<Option<_>>()?;
        Some(Graph { points, files })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Graph {
        let of = |xs: &[u32]| Point::Result(xs.into());
        Graph {
            points: vec![
                Point::Input(10),
                Point::Input(20),
                of(&[0]),
                of(&[1]),
                of(&[2, 3]),
            ],
            files: vec![
                ("a".into(), vec![2]),
                ("b".into(), vec![3]),
                ("c".into(), vec![4]),
            ],
        }
    }

    fn affected(g: &Graph, inputs: &[u64]) -> Vec<String> {
        let changed = inputs.iter().copied().collect();
        g.affected(&changed).map(String::from).collect()
    }

    #[test]
    fn a_change_reaches_files_through_results() {
        let g = sample();
        assert_eq!(affected(&g, &[10]), ["a", "c"]);
        assert_eq!(affected(&g, &[20]), ["b", "c"]);
        assert!(affected(&g, &[30]).is_empty());
    }

    #[test]
    fn dropped_files_take_their_points_with_them() {
        let mut g = sample();
        g.retain(|p| p == "b");
        assert_eq!(g.points.len(), 2);
        assert_eq!(affected(&g, &[20]), ["b"]);
        assert!(affected(&g, &[10]).is_empty());
    }

    #[test]
    fn a_graph_reads_back_the_same() {
        let bytes = sample().to_bytes();
        assert_eq!(Graph::read(&mut Reader::new(&bytes)), Some(sample()));
        assert!((0..bytes.len()).all(|n| Graph::read(&mut Reader::new(&bytes[..n])).is_none()));
    }
}
