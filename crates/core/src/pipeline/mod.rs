//! Checking a source tree in one pass, reusing what the last one left.
//!
//! Each file is parsed once, into the links other files need and the IR its own facts are made
//! from. Then every file is linked and the rules' per-file part run on its facts, which leaves
//! a few rows. A saved state keeps links and rows, so the next run parses only files that
//! changed and links only those and the files whose facts were made from something that did.

mod data;
mod emit;
mod extract;
mod redo;
mod store;
mod terms;
mod tree;
mod unit;

use crate::args::ArgReads;
use crate::facts::{LANGUAGES, Patterns};
use crate::program::{Manifests, is_manifest};
use data::{Data, Span};
use grasp_engine::batch::Batch;
use grasp_engine::demand::Units;
use grasp_engine::split::Local;
use grasp_ir::Want;
use rustc_hash::FxHashMap;
use std::time::Instant;
use store::{Record, State};

pub(crate) use extract::threads;
pub(crate) use store::Place;
pub(crate) use tree::Tree;

/// One revision to evaluate, and with what.
pub(crate) struct Side<'a> {
    pub local: &'a Local,
    /// What facts the rules can match.
    pub tests: &'a Patterns,
    /// Which arguments of calls they look at, or None for any.
    pub args: Option<ArgReads>,
    pub want: Want,
    /// Its facts are `was(..)`.
    pub base: bool,
    /// Where to keep state between runs.
    pub place: Option<Place>,
}

#[derive(Default)]
pub(crate) struct Done {
    /// Files that do not parse.
    pub broken: Vec<String>,
    pub facts: usize,
    /// Files that had to be parsed.
    pub parsed: usize,
    pub parse: f64,
    pub link: f64,
}

/// What an earlier run saved.
struct Saved {
    state: State,
    /// Each saved file's number in the current tree.
    now: Vec<Option<usize>>,
}

/// The rows of a tree's units, and those that follow from the rules alone.
#[derive(Default)]
pub(crate) struct Rows {
    constant: Vec<u8>,
    data: Option<Data>,
    spans: Vec<Span>,
}

impl Units for Rows {
    fn count(&self) -> usize {
        self.spans.len() + 1
    }

    fn read<'a>(&'a self, unit: usize, buf: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        match unit.checked_sub(1) {
            None => Some(&self.constant),
            Some(i) => self.data.as_ref()?.read(*self.spans.get(i)?, buf),
        }
    }
}

/// Evaluate a tree's files.
pub(crate) fn run(side: &Side, mut tree: Tree) -> Result<(Rows, Done), String> {
    let t = Instant::now();
    let manifests: Vec<(String, Vec<u8>)> = (0..tree.files.len())
        .filter(|&i| is_manifest(&tree.files[i].path))
        .map(|i| Ok((tree.files[i].path.clone(), tree.read(i)?)))
        .collect::<Result<_, String>>()?;
    let names = Manifests::from_files(&manifests, tree.files.iter().map(|f| f.path.as_str()));
    tree.files.retain(|f| !is_manifest(&f.path));

    let mut rows = Rows {
        constant: Batch::new(side.local.clone())?.constant(),
        ..Rows::default()
    };
    if side.base && side.local.rules.is_empty() {
        return Ok((rows, Done::default())); // no rule looks at the base revision
    }

    let mut saved = side
        .place
        .as_ref()
        .and_then(State::open)
        .map(|state| Saved {
            now: vec![None; state.files.len()],
            state,
        });
    let (mut all, mut stale) = records(&tree, &names, saved.as_mut());
    let same = |s: &Saved| stale.is_empty() && s.now.iter().all(Option::is_some);
    let mut done = Done::default();
    let data = match saved {
        Some(s) if same(&s) => s.state.data,
        saved => {
            let saved = saved.and_then(|s| Some((s.state.relations()?, s)));
            if saved.is_none() {
                (all, stale) = records(&tree, &names, None);
            }
            let (data, d) = redo::redo(side, &mut tree, &mut all, stale, saved, t)?;
            done = d;
            data
        }
    };
    rows.spans = all.iter().map(|r| r.rows).filter(|r| r.1 > 0).collect();
    rows.data = Some(data);
    done.facts = all.iter().map(|r| r.facts as usize).sum();
    all.sort_by_key(|r| r.lang); // files are reported language by language
    done.broken = all
        .iter()
        .filter_map(|r| Some(format!("{}: {}", r.path, r.error.as_ref()?)))
        .collect();
    Ok((rows, done))
}

/// A language by its number in `LANGUAGES`.
fn number(lang: &str) -> u8 {
    LANGUAGES.iter().position(|x| *x == lang).unwrap_or(0) as u8
}

/// A record per file, from the saved state where that knows the file, and the files whose
/// content may differ from what is recorded.
fn records(
    tree: &Tree,
    names: &Manifests,
    mut saved: Option<&mut Saved>,
) -> (Vec<Record>, Vec<usize>) {
    let by_path: FxHashMap<String, usize> = saved
        .iter()
        .flat_map(|s| s.state.files.iter().enumerate())
        .map(|(i, f)| (f.path.clone(), i))
        .collect();
    let (mut records, mut stale) = (vec![], vec![]);
    for (i, f) in tree.files.iter().enumerate() {
        let lang = f.lang.unwrap_or_default();
        let module = names.module(&f.path, lang);
        let lang = number(lang);
        let mut r = Record {
            path: f.path.clone(),
            lang,
            ..Record::default()
        };
        if let (Some(s), Some(&o)) = (saved.as_mut(), by_path.get(&f.path)) {
            s.now[o] = Some(i);
            // A manifest can rename a module whose file did not change.
            if s.state.files[o].module == module && s.state.files[o].lang == lang {
                r = s.state.files[o].clone();
            }
        }
        if f.stamp.is_empty() || r.stamp != f.stamp {
            stale.push(i);
        }
        r.module = module;
        records.push(r);
    }
    (records, stale)
}
