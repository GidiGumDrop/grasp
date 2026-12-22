//! Bringing a state up to date: parse what changed, find what that affects, link both, save.

use crate::facts::LANGUAGES;
use crate::pipeline::data::{DAMAGED, Data, Span, scratch, written};
use crate::pipeline::emit::{Emit, Job, Message, Modules};
use crate::pipeline::extract::Extract;
use crate::pipeline::store::{Draft, Record, Relations, Row, Symbols, make_dir, prune};
use crate::pipeline::unit::{same, units};
use crate::pipeline::{Done, Saved, Side, Tree, lang};
use grasp_bytes::Reader;
use grasp_link::graph::Graph;
use grasp_link::links::changed;
use grasp_link::merges;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// States kept in one directory: more than anyone works on at a time.
const KEEP: usize = 64;

/// Where a graph is, and the current number of each file it is about.
type Member = (Span, Vec<Option<usize>>);

fn poisoned<E>(_: E) -> String {
    "a worker failed".to_string()
}

struct Redo<'a> {
    side: &'a Side<'a>,
    tree: &'a Tree,
    records: &'a mut Vec<Record>,
    /// Links and rows: what is saved.
    data: Data,
    /// Whether `data` is the saved state's, with all it holds.
    grows: bool,
    symbols: Vec<Row>,
    /// Packed IRs of the files to link, needed for this run only.
    rests: Data,
    parsed: FxHashMap<usize, Unlinked>,
    damaged: Arc<AtomicBool>,
}

/// Where a parsed file's IR is, and the symbols it has links for.
struct Unlinked {
    rest: Span,
    own: Arc<[u64]>,
}

/// Parse the files in `stale` and link them and whatever they affect. Gives the data the
/// records then point into.
pub(super) fn redo(
    side: &Side,
    tree: &mut Tree,
    records: &mut Vec<Record>,
    stale: Vec<usize>,
    saved: Option<(Relations, Saved)>,
    start: Instant,
) -> Result<(Data, Done), String> {
    let place = side.place.as_ref().filter(|p| make_dir(p).is_some());
    // Without room for scratch data there is none for a state either.
    let rests = place.and_then(|p| scratch(&p.path));
    let place = place.filter(|_| rests.is_some());
    if let Some(now) = rests.as_ref().and_then(written) {
        tree.distrust_since(now);
    }
    let grown = match (place, &saved) {
        (Some(p), Some((relations, s))) => Draft::grow(p, &s.state, relations),
        _ => None,
    };
    let grows = grown.is_some();
    let (draft, data) = match grown.or_else(|| place.and_then(Draft::new)) {
        Some((draft, data)) => (Some(draft), data),
        None => (None, Data::memory()),
    };
    let rests = match rests {
        Some(file) => Data::disk(file, 0),
        None => Data::memory(),
    };
    for (r, f) in records.iter_mut().zip(&tree.files) {
        r.stamp.clone_from(&f.stamp);
    }
    let mut r = Redo {
        side,
        tree,
        records,
        data,
        grows,
        symbols: vec![],
        rests,
        parsed: FxHashMap::default(),
        damaged: Arc::default(),
    };
    r.parse(stale, true)?;
    let mut graphs: Vec<Span> = vec![];
    if let Some((mut relations, mut s)) = saved {
        r.keep_links(&relations.symbols, &s)?;
        r.symbols.sort_unstable();
        let old = units(&relations.symbols, s.state.files.len());
        let (more, members) = r.dependents(&mut relations, &mut s)?;
        let more = r.whole_units(more, &old, &s.now);
        r.parse(more, false)?;
        graphs = r.keep_rows(&members, &s)?;
    }
    let parse = start.elapsed().as_secs_f64();
    let parsed = r.parsed.len();
    let t = Instant::now();
    r.symbols.sort_unstable();
    graphs.extend(r.link(draft.is_some())?);
    if r.damaged.load(Ordering::Relaxed) {
        return Err(DAMAGED.to_string());
    }
    let (data, rests) = (r.data, r.rests);
    // Freeing a file takes a while, and nothing waits for it.
    std::thread::spawn(move || drop(rests));
    if let Some(draft) = draft {
        let symbols = r.symbols;
        let relations = Relations { symbols, graphs };
        // Without a saved state the next run is slower, no more.
        if draft.finish(&data, r.records, &relations).is_ok()
            && let Some(dir) = place.and_then(|p| p.path.parent())
        {
            prune(dir, KEEP);
        }
    }
    let link = t.elapsed().as_secs_f64();
    Ok((
        data,
        Done {
            parsed,
            parse,
            link,
            ..Done::default()
        },
    ))
}

impl Redo<'_> {
    /// Parse files. With `changed`, those whose content is the recorded one are left alone, and
    /// the links of the others become the current ones.
    fn parse(&mut self, files: Vec<usize>, changed: bool) -> Result<(), String> {
        let wanted: FxHashSet<&'static str> = self.side.tests.keys().copied().collect();
        let modules: Vec<_> = self.records.iter().map(|r| r.module.clone()).collect();
        let known: Vec<Option<Vec<u8>>> = self
            .records
            .iter()
            .map(|r| (changed && !r.content.is_empty()).then(|| r.content.clone()))
            .collect();
        let extract = Extract {
            tree: self.tree,
            modules: &modules,
            known: &known,
            want: self.side.want,
            link: grasp_link::needs_link(&wanted),
            wanted: &wanted,
            tests: self.side.tests,
            links: changed.then_some(&self.data),
            rests: &self.rests,
        };
        extract.each(files, &mut |p| {
            let Some(new) = p.new else { return Ok(()) };
            let r = &mut self.records[p.file];
            if changed {
                r.content = p.content;
                r.links = new.links.span;
                let rows = new.links.rows.iter();
                self.symbols.extend(rows.map(|r| (r.0, p.file as u32, r.1)));
                r.modules = new.modules;
                r.error = new.error;
            }
            let unlinked = Unlinked {
                rest: new.rest,
                own: new.own,
            };
            self.parsed.insert(p.file, unlinked);
            Ok(())
        })
    }

    /// A piece of the saved state in the new data.
    fn carry(&mut self, from: &Data, span: Span) -> Result<Span, String> {
        match self.grows {
            true => Ok(span),
            false => self.data.copy(from, span),
        }
    }

    /// Carry the links of files that did not change over to the new data.
    fn keep_links(&mut self, symbols: &[Row], s: &Saved) -> Result<(), String> {
        let mut moved: FxHashMap<usize, (u64, u64)> = FxHashMap::default();
        for i in 0..self.records.len() {
            if !self.parsed.contains_key(&i) {
                let from = self.records[i].links;
                let to = self.carry(&s.state.data, from)?;
                self.records[i].links = to;
                moved.insert(i, (from.0, to.0));
            }
        }
        for &(hash, file, (at, len)) in symbols {
            let Some(i) = s.now.get(file as usize).copied().flatten() else {
                continue;
            };
            if let Some((from, to)) = moved.get(&i) {
                // A symbol without an entry has no place to move.
                let at = if len == 0 { 0 } else { at - from + to };
                self.symbols.push((hash, i as u32, (at, len)));
            }
        }
        Ok(())
    }

    /// `files` and those to link with what is parsed or in `files`, less what is parsed: a unit
    /// is linked as a whole, and also when it has other files than before.
    fn whole_units(&self, files: Vec<usize>, old: &[usize], now: &[Option<usize>]) -> Vec<usize> {
        let units = units(&self.symbols, self.records.len());
        let same = same(&units, old, &before(now, self.records.len()));
        let mut again: Vec<bool> = same.iter().map(|ok| !ok).collect();
        for &i in files.iter().chain(self.parsed.keys()) {
            again[units[i]] = true;
        }
        (0..units.len())
            .filter(|&i| again[units[i]] && !self.parsed.contains_key(&i))
            .collect()
    }

    /// Carry over the rows of units that are not linked again, and what they were made from.
    fn keep_rows(&mut self, graphs: &[Member], s: &Saved) -> Result<Vec<Span>, String> {
        for i in 0..self.records.len() {
            if self.parsed.contains_key(&i) {
                (self.records[i].rows, self.records[i].facts) = ((0, 0), 0);
            } else {
                self.records[i].rows = self.carry(&s.state.data, self.records[i].rows)?;
            }
        }
        let keep: FxHashSet<&str> = (0..self.records.len())
            .filter(|i| !self.parsed.contains_key(i))
            .map(|i| &*self.records[i].path)
            .collect();
        let mut kept = vec![];
        for (at, files) in graphs {
            let stays = |f: &Option<usize>| f.is_some_and(|i| !self.parsed.contains_key(&i));
            if files.iter().all(stays) {
                kept.push(match self.grows {
                    true => *at,
                    false => self.data.copy(&s.state.data, *at)?,
                });
            } else if files.iter().any(stays) {
                let mut g = read_graph(&s.state.data, *at)?;
                g.retain(|p| keep.contains(p));
                kept.push(self.data.add(&g.to_bytes())?);
            }
        }
        Ok(kept)
    }

    /// Files that did not change but whose facts may have, after what the others say did. Also
    /// gives what files each saved graph is about.
    fn dependents(
        &mut self,
        old: &mut Relations,
        s: &mut Saved,
    ) -> Result<(Vec<usize>, Vec<Member>), String> {
        let inputs = self.changes(old, s)?;
        let number: FxHashMap<&str, usize> = self
            .records
            .iter()
            .enumerate()
            .map(|(i, r)| (&*r.path, i))
            .collect();
        let mut out: FxHashSet<usize> = FxHashSet::default();
        let mut members = vec![];
        for &at in &old.graphs {
            let g = read_graph(&s.state.data, at)?;
            out.extend(g.affected(&inputs).filter_map(|p| number.get(p)));
            let files = g.files.iter().map(|(p, _)| number.get(&**p).copied());
            members.push((at, files.collect()));
        }
        out.retain(|i| !self.parsed.contains_key(i));
        let mut out: Vec<usize> = out.into_iter().collect();
        out.sort_unstable();
        Ok((out, members))
    }

    /// What linking reads that is not what it was.
    fn changes(&mut self, old: &mut Relations, s: &mut Saved) -> Result<FxHashSet<u64>, String> {
        let gone = |f: usize| s.now[f].is_none_or(|i| self.parsed.contains_key(&i));
        let fresh = |f: usize| self.parsed.contains_key(&f);
        let mut entries: Vec<Vec<Vec<u8>>> = LANGUAGES.iter().map(|_| vec![]).collect();
        let mut collect =
            |data: &Data, rows: &[Row], files: &[Record], hit: &dyn Fn(usize) -> bool| {
                for (_, file, span) in rows.iter().filter(|r| hit(r.1 as usize)) {
                    if span.1 > 0 {
                        let l = usize::from(lang(&files[*file as usize].path));
                        match data.get(*span) {
                            Some(bytes) => entries[l].push(bytes),
                            None => self.damaged.store(true, Ordering::Relaxed),
                        }
                    }
                }
            };
        collect(&s.state.data, &old.symbols, &s.state.files, &gone);
        collect(&self.data, &self.symbols, self.records, &fresh);

        let (before, after) = (by_language(&s.state.files), by_language(self.records));
        let langs = |files: &[Record]| Arc::new(files.iter().map(|r| lang(&r.path)).collect());
        let (old_langs, new_langs) = (langs(&s.state.files), langs(self.records));
        let (old_rows, new_rows) = (
            Arc::new(std::mem::take(&mut old.symbols)),
            Arc::new(std::mem::take(&mut self.symbols)),
        );
        let old_data = share(&mut s.state.data);
        let new_data = share(&mut self.data);
        let mut inputs: FxHashSet<u64> = FxHashSet::default();
        for l in 0..LANGUAGES.len() {
            if entries[l].is_empty() && before[l] == after[l] {
                continue;
            }
            let view = |data: &Arc<Data>, rows: &Arc<Vec<Row>>, langs: &Arc<Vec<u8>>| {
                Arc::new(Symbols {
                    data: data.clone(),
                    rows: rows.clone(),
                    langs: langs.clone(),
                    lang: l as u8,
                    damaged: self.damaged.clone(),
                })
            };
            inputs.extend(changed(
                merges(LANGUAGES[l]),
                (&before[l], view(&old_data, &old_rows, &old_langs)),
                (&after[l], view(&new_data, &new_rows, &new_langs)),
                entries[l].iter().map(Vec::as_slice),
            ));
        }
        s.state.data = unshare(old_data)?;
        self.data = unshare(new_data)?;
        self.symbols = Arc::try_unwrap(new_rows).map_err(poisoned)?;
        Ok(inputs)
    }

    /// Link the parsed files and run the rules on their facts, keeping the rows that gives.
    fn link(&mut self, track: bool) -> Result<Vec<Span>, String> {
        let langs: Arc<Vec<u8>> = Arc::new(self.records.iter().map(|r| lang(&r.path)).collect());
        let units = units(&self.symbols, self.records.len());
        let mut jobs: BTreeMap<usize, Vec<Job>> = BTreeMap::new();
        for (i, Unlinked { rest, own }) in std::mem::take(&mut self.parsed) {
            jobs.entry(units[i]).or_default().push(Job {
                file: i,
                path: &self.tree.files[i].path,
                lang: langs[i],
                rest,
                own,
            });
        }
        let mut jobs: Vec<Vec<Job>> = jobs.into_values().collect();
        jobs.iter_mut()
            .for_each(|u| u.sort_unstable_by_key(|j| j.file));
        let links = share(&mut self.data);
        let rows = Arc::new(std::mem::take(&mut self.symbols));
        let symbols: Vec<Arc<Symbols>> = (0..LANGUAGES.len() as u8)
            .map(|lang| {
                Arc::new(Symbols {
                    data: links.clone(),
                    rows: rows.clone(),
                    langs: langs.clone(),
                    lang,
                    damaged: self.damaged.clone(),
                })
            })
            .collect();
        let emit = Emit {
            local: self.side.local,
            tests: self.side.tests,
            args: self.side.args.as_ref(),
            base: self.side.base,
            rests: &self.rests,
            out: &links,
            modules: &by_language(self.records),
            symbols: &symbols,
            track,
        };
        let mut graphs = vec![];
        emit.each(&jobs, &mut |m| {
            match m {
                Message::Rows(new) => {
                    let r = &mut self.records[new.file];
                    (r.facts, r.rows) = (new.facts as u32, new.rows);
                }
                Message::Graph(at) => graphs.push(at),
            }
            Ok(())
        })?;
        drop(symbols);
        self.symbols = Arc::try_unwrap(rows).map_err(poisoned)?;
        self.data = unshare(links)?;
        Ok(graphs)
    }
}

fn read_graph(data: &Data, at: Span) -> Result<Graph, String> {
    data.get(at)
        .and_then(|b| Graph::read(&mut Reader::new(&b)))
        .ok_or_else(|| DAMAGED.to_string())
}

/// Each current file's number in the saved state, from the reverse.
fn before(now: &[Option<usize>], files: usize) -> Vec<Option<usize>> {
    let mut out = vec![None; files];
    for (o, i) in now.iter().enumerate() {
        if let Some(i) = *i {
            out[i] = Some(o);
        }
    }
    out
}

/// Lend data to linkers, which hold what they look symbols up in.
fn share(data: &mut Data) -> Arc<Data> {
    Arc::new(std::mem::replace(data, Data::memory()))
}

fn unshare(data: Arc<Data>) -> Result<Data, String> {
    Arc::try_unwrap(data).map_err(poisoned)
}

/// Each language's modules, by path.
fn by_language(records: &[Record]) -> Vec<Modules> {
    let mut out: Vec<Modules> = LANGUAGES.iter().map(|_| vec![]).collect();
    for r in records {
        out[usize::from(lang(&r.path))].extend(r.modules.iter().cloned());
    }
    out
}
