//! Linking files and evaluating the rules on each unit's facts, on every core. A thread links
//! neighbouring files, which share most of what they refer to.

use crate::args::ArgReads;
use crate::facts::{LANGUAGES, Patterns, matches_args, may_match};
use crate::pipeline::data::{Data, Span};
use crate::pipeline::extract::threads;
use crate::pipeline::store::Symbols;
use crate::pipeline::terms::Interner;
use grasp_engine::batch::Batch;
use grasp_engine::split::Local;
use grasp_engine::store::Id;
use grasp_link::links::Links;
use grasp_link::{A, Args, EmitFilter, Linker};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;

/// A file to link: its number and language, where its packed IR is, and the hashes of the
/// symbols it has links for.
pub(crate) struct Job<'a> {
    pub file: usize,
    pub path: &'a str,
    pub lang: u8,
    pub rest: Span,
    pub own: Arc<[u64]>,
}

const UNREADABLE: &str = "a parsed file cannot be read back";

/// A linker that holds this much is replaced by a new one, which looks up again what the files
/// after it still refer to.
const LARGE: usize = 12_000;

/// One language's modules, by path.
pub(crate) type Modules = Vec<(String, Vec<String>)>;

pub(crate) struct Emit<'a> {
    pub local: &'a Local,
    pub tests: &'a Patterns,
    pub args: Option<&'a ArgReads>,
    pub base: bool,
    /// Packed IRs.
    pub rests: &'a Data,
    /// Where to put what linking gives.
    pub out: &'a Data,
    pub modules: &'a [Modules],
    pub symbols: &'a [Arc<Symbols>],
    /// Whether to keep what each file was made from.
    pub track: bool,
}

/// One unit's rows, how many facts gave them, and its first file.
pub(crate) struct Rows {
    pub file: usize,
    pub rows: Span,
    pub facts: usize,
}

/// What linking gives.
pub(crate) enum Message {
    Rows(Rows),
    /// What the files one linker linked were made from, as it is saved.
    Graph(Span),
}

impl Emit<'_> {
    /// Rows of each unit of jobs, and what they were made from, in no particular order.
    pub fn each(
        &self,
        jobs: &[Vec<Job<'_>>],
        sink: &mut dyn FnMut(Message) -> Result<(), String>,
    ) -> Result<(), String> {
        // Neighbours in one piece, but where there are few units, not many in one.
        const PIECES: usize = 16;
        let files: usize = jobs.iter().map(Vec::len).sum();
        let threads = threads(files);
        let chunk = (jobs.len() / (threads * PIECES)).clamp(1, 16);
        let chunks: Vec<&[Vec<Job<'_>>]> = jobs.chunks(chunk).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            let (tx, rx) = channel();
            for _ in 0..threads {
                let (tx, chunks, next) = (tx.clone(), &chunks, &next);
                s.spawn(move || {
                    let mut send = |m| tx.send(Ok(m)).map_err(|e| e.to_string());
                    let take = || chunks.get(next.fetch_add(1, Ordering::Relaxed)).copied();
                    if let Err(e) = self.work(take, &mut send) {
                        let _ = tx.send(Err(e));
                    }
                });
            }
            drop(tx);
            rx.into_iter().try_for_each(|m| sink(m?))
        })
    }

    fn work<'j>(
        &self,
        take: impl Fn() -> Option<&'j [Vec<Job<'j>>]>,
        send: &mut dyn FnMut(Message) -> Result<(), String>,
    ) -> Result<(), String> {
        let wanted: FxHashSet<&'static str> = self.tests.keys().copied().collect();
        let mut sink = Sink {
            batch: Batch::new(self.local.clone())?,
            tests: self.tests,
            args: self.args,
            base: self.base,
            wanted,
            rels: FxHashMap::default(),
            ids: vec![],
            interner: Interner::default(),
        };
        let mut packed = vec![];
        let mut linkers: Vec<Option<Linker>> = LANGUAGES.iter().map(|_| None).collect();
        while let Some(jobs) = take() {
            for unit in jobs {
                for job in unit {
                    let lang = usize::from(job.lang);
                    let lk = linkers[lang].get_or_insert_with(|| {
                        let links: Arc<dyn Links> = self.symbols[lang].clone();
                        let modules = self.modules[lang].iter();
                        Linker::over(LANGUAGES[lang], modules, links, self.track)
                    });
                    let bytes = self.rests.read(job.rest, &mut packed);
                    let bytes = bytes.ok_or(UNREADABLE)?;
                    sink.file(lk, job, bytes)?;
                    lk.end_file(job.path);
                }
                for linker in &mut linkers {
                    if let Some(mut lk) = linker.take_if(|lk| lk.size() > LARGE)
                        && self.track
                    {
                        send(Message::Graph(self.out.add(&lk.take_graph().to_bytes())?))?;
                    }
                }
                let (rows, facts) = sink.batch.finish()?;
                let (file, rows) = (unit[0].file, self.out.add(&rows)?);
                send(Message::Rows(Rows { file, rows, facts }))?;
            }
        }
        for mut lk in linkers.into_iter().flatten() {
            if self.track {
                send(Message::Graph(self.out.add(&lk.take_graph().to_bytes())?))?;
            }
        }
        Ok(())
    }
}

/// Puts one file's facts, those some rule could match, into a batch.
struct Sink<'a> {
    batch: Batch,
    tests: &'a Patterns,
    base: bool,
    args: Option<&'a ArgReads>,
    wanted: FxHashSet<&'static str>,
    rels: FxHashMap<(&'static str, usize), Option<usize>>,
    ids: Vec<Id>,
    interner: Interner,
}

impl Sink<'_> {
    fn file(&mut self, lk: &mut Linker, job: &Job, packed: &[u8]) -> Result<(), String> {
        let mut err: Option<String> = None;
        let Sink {
            batch,
            tests,
            base,
            rels,
            ids,
            interner,
            ..
        } = self;
        interner.start(job.path, batch.terms());
        let mut push = |pred: &'static str, args: &[A]| {
            if err.is_some() || !matches_args(tests, pred, args) {
                return;
            }
            let rel = *rels
                .entry((pred, args.len()))
                .or_insert_with(|| match base {
                    true => batch.source(&grasp_engine::syntax::was(pred), args.len()),
                    false => batch.source(pred, args.len()),
                });
            let Some(rel) = rel else { return };
            ids.clear();
            for a in args {
                match interner.id(a, batch.terms()) {
                    Ok(id) => ids.push(id),
                    Err(e) => {
                        err = Some(e);
                        return;
                    }
                }
            }
            batch.insert(rel, ids);
        };
        let filter = EmitFilter {
            may: Some(&|pred, i, arg| may_match(self.tests, pred, i, arg)),
            args: self.args.map(|a| a as &dyn Args),
        };
        lk.stream_packed_facts(packed, job.own.clone(), &self.wanted, filter, &mut push)
            .ok_or(UNREADABLE)?;
        err.map_or(Ok(()), Err)
    }
}
