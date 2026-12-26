//! What a run leaves for the next one, in one file: per source file its links and the rows its
//! facts gave, and what those rows were made from. Results are appended as they are produced,
//! so a run holds few of them; the tables that say where each is follow, and the file starts
//! with where those are. A run that finds changes adds to the file and then sets that start, so
//! what was saved before stays readable until what replaces it is complete. Once much of a file
//! is of no use any more, a new one takes its place. One that is damaged or was made by another
//! build or other rules reads as absent.

use crate::pipeline::data::{Data, SUM, Span, TEMP, create, pack, seal};
use grasp_bytes::{Reader, Writer};
use grasp_link::links;
use std::fs::File;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One source file.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Record {
    pub path: String,
    /// The number of its language.
    pub lang: u8,
    pub stamp: Vec<u8>,
    /// SHA-256 of the content.
    pub content: Vec<u8>,
    /// How the extractor was told to name its module.
    pub module: (String, String),
    pub error: Option<String>,
    pub modules: Vec<(String, Vec<String>)>,
    pub links: Span,
    /// The rows its unit gives, for the first file of one.
    pub rows: Span,
    /// Facts the rows were made from.
    pub facts: u32,
}

/// A symbol a file has facts about: its hash, the file's number, and the entry in the file's
/// links if there is one, else an empty span.
pub(crate) type Row = (u64, u32, Span);

/// What files are to each other, which only a run that finds a change asks for.
#[derive(Default)]
pub(crate) struct Relations {
    /// Sorted by hash, then file.
    pub symbols: Vec<Row>,
    /// Where each `Graph` is.
    pub graphs: Vec<Span>,
}

/// A state that was opened.
pub(crate) struct State {
    pub data: Data,
    pub files: Vec<Record>,
    relations: Span,
    /// The file's device and inode.
    id: (u64, u64),
}

/// Symbols of one language, over the files whose numbers are in `langs`.
pub(crate) struct Symbols {
    pub data: Arc<Data>,
    pub rows: Arc<Vec<Row>>,
    /// The language of each file, by number.
    pub langs: Arc<Vec<u8>>,
    pub lang: u8,
    /// Set when an entry could not be read: what was made without it is wrong.
    pub damaged: Arc<AtomicBool>,
}

impl links::Links for Symbols {
    fn entries(&self, hash: u64, f: &mut dyn FnMut(&[u8])) {
        let from = self.rows.partition_point(|r| r.0 < hash);
        let mut buf = vec![];
        for (_, file, span) in self.rows[from..].iter().take_while(|r| r.0 == hash) {
            if span.1 > 0 && self.langs.get(*file as usize) == Some(&self.lang) {
                match self.data.read(*span, &mut buf) {
                    Some(bytes) => f(bytes),
                    None => self.damaged.store(true, Ordering::Relaxed),
                }
            }
        }
    }
}

/// A file's links as they are saved.
#[derive(Default)]
pub(crate) struct Links {
    /// Where all of them are.
    pub span: Span,
    /// The symbols the file has facts about, with where their entries are.
    pub rows: Vec<(u64, Span)>,
}

impl Links {
    /// Save each entry as a piece of its own, inside one that is copied as a whole. `owners` are
    /// the hashes of symbols the file has facts but no links for, too.
    pub fn save(data: &Data, entries: &[(u64, Vec<u8>)], owners: &[u64]) -> Result<Links, String> {
        let size = entries.iter().map(|e| e.1.len() + SUM).sum::<usize>() + SUM;
        let mut all = Vec::with_capacity(size);
        let mut rows = Vec::with_capacity(owners.len().max(entries.len()));
        for (hash, bytes) in entries {
            rows.push((*hash, pack(&mut all, bytes)?));
        }
        seal(&mut all);
        let span = data.append_sealed(&all)?;
        rows.iter_mut().for_each(|r| r.1.0 += span.0);
        let more = owners
            .iter()
            .filter(|h| entries.binary_search_by_key(*h, |e| e.0).is_err());
        rows.extend(more.map(|h| (*h, (0, 0))));
        Ok(Links { span, rows })
    }
}

/// A file starts with this and where its end is: a span of the tables of relations and files,
/// and the key.
const MAGIC: &[u8; 8] = b"grasp-s8";
const START: usize = 8 + 8 + 8;

/// Where state is kept, and what it must have been made with to be used.
#[derive(Clone)]
pub(crate) struct Place {
    pub path: PathBuf,
    pub key: [u8; 32],
}

/// A state being written.
pub(crate) struct Draft {
    place: Place,
    file: File,
    /// The name a new file has until it is finished: one nobody looks for.
    temp: Option<PathBuf>,
}

impl Draft {
    /// An empty file beside `place`.
    pub fn new(place: &Place) -> Option<(Draft, Data)> {
        let (file, temp) = create(&place.path)?;
        file.write_all_at(&[0; START], 0).ok()?;
        let data = Data::disk(file.try_clone().ok()?, START as u64);
        let draft = Draft {
            place: place.clone(),
            file,
            temp: Some(temp),
        };
        Some((draft, data))
    }

    /// The file of `state`, to add to, unless another run is doing that or too little of the
    /// file is still of use.
    pub fn grow(place: &Place, state: &State, relations: &Relations) -> Option<(Draft, Data)> {
        const SLACK: u64 = 1 << 20;
        let pieces = state.files.iter().flat_map(|r| [r.links, r.rows]);
        let used: u64 = pieces
            .chain(relations.graphs.iter().copied())
            .map(|s| u64::from(s.1))
            .sum();
        let file = File::options()
            .read(true)
            .write(true)
            .open(&place.path)
            .ok()?;
        let m = file.metadata().ok()?;
        if m.len() > 2 * used + SLACK || (m.dev(), m.ino()) != state.id {
            return None;
        }
        // Held until both handles are closed.
        file.try_lock().ok()?;
        let len = file.metadata().ok()?.len();
        let data = Data::disk(file.try_clone().ok()?, len);
        let draft = Draft {
            place: place.clone(),
            file,
            temp: None,
        };
        Some((draft, data))
    }

    pub fn finish(
        self,
        data: &Data,
        files: &[Record],
        relations: &Relations,
    ) -> Result<(), String> {
        let mut end = Writer::default();
        for table in [relations.encode(), encode_files(files)] {
            put_span(&mut end, data.add(&table)?);
        }
        end.raw(&self.place.key);
        let (at, len) = data.add(&end.done())?;
        let mut start = Writer::default();
        start.raw(MAGIC);
        start.fixed(at);
        start.fixed(len.into());
        let written = self.file.write_all_at(&start.done(), 0);
        written.map_err(|e| e.to_string())?;
        match &self.temp {
            Some(t) => std::fs::rename(t, &self.place.path).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(t) = &self.temp {
            // Gone already when it was finished.
            let _ = std::fs::remove_file(t);
        }
    }
}

/// Make the directory states are kept in, for this user alone.
pub(crate) fn make_dir(place: &Place) -> Option<()> {
    let dir = place.path.parent()?;
    if !dir.is_dir() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .create(dir)
            .ok()?;
        let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        std::fs::set_permissions(dir, private).ok()?;
    }
    Some(())
}

fn put_span(w: &mut Writer, (at, len): Span) {
    w.num(at);
    w.num(len.into());
}

fn small(n: u64) -> Option<u32> {
    u32::try_from(n).ok()
}

fn span(r: &mut Reader) -> Option<Span> {
    Some((r.num()?, small(r.num()?)?))
}

fn encode_files(files: &[Record]) -> Vec<u8> {
    let mut w = Writer::default();
    w.num(files.len() as u64);
    for f in files {
        w.str(&f.path);
        w.byte(f.lang);
        w.bytes(&f.stamp);
        w.bytes(&f.content);
        w.str(&f.module.0);
        w.str(&f.module.1);
        w.byte(f.error.is_some().into());
        w.str(f.error.as_deref().unwrap_or(""));
        w.num(f.modules.len() as u64);
        for (name, stars) in &f.modules {
            w.str(name);
            w.num(stars.len() as u64);
            stars.iter().for_each(|s| w.str(s));
        }
        put_span(&mut w, f.links);
        put_span(&mut w, f.rows);
        w.num(f.facts.into());
    }
    w.done()
}

fn decode_files(bytes: &[u8]) -> Option<Vec<Record>> {
    let mut r = Reader::new(bytes);
    let mut files = Vec::with_capacity(r.clone().count()?);
    for _ in 0..r.count()? {
        files.push(Record {
            path: r.str()?.to_string(),
            lang: r.byte()?,
            stamp: r.bytes()?.to_vec(),
            content: r.bytes()?.to_vec(),
            module: (r.str()?.to_string(), r.str()?.to_string()),
            error: {
                let is = r.byte()? != 0;
                let text = r.str()?;
                is.then(|| text.to_string())
            },
            modules: (0..r.count()?)
                .map(|_| {
                    let name = r.str()?.to_string();
                    let stars = (0..r.count()?).map(|_| r.str().map(String::from));
                    Some((name, stars.collect::<Option<_>>()?))
                })
                .collect::<Option<_>>()?,
            links: span(&mut r)?,
            rows: span(&mut r)?,
            facts: small(r.num()?)?,
        });
    }
    r.at_end().then_some(files)
}

impl Relations {
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.num(self.symbols.len() as u64);
        for (hash, file, at) in &self.symbols {
            w.fixed(*hash);
            w.num((*file).into());
            put_span(&mut w, *at);
        }
        w.num(self.graphs.len() as u64);
        self.graphs.iter().for_each(|&g| put_span(&mut w, g));
        w.done()
    }

    fn decode(bytes: &[u8]) -> Option<Relations> {
        let mut r = Reader::new(bytes);
        let mut symbols = Vec::with_capacity(r.clone().count()?);
        for _ in 0..r.count()? {
            symbols.push((r.fixed()?, small(r.num()?)?, span(&mut r)?));
        }
        let graphs = (0..r.count()?)
            .map(|_| span(&mut r))
            .collect::<Option<_>>()?;
        r.at_end().then_some(Relations { symbols, graphs })
    }
}

impl State {
    /// The state at `place`, else the latest one elsewhere in its directory that fits its key,
    /// such as another worktree's: what it holds goes by relative path and content.
    pub fn open(place: &Place) -> Option<State> {
        State::read(&place.path, &place.key).or_else(|| {
            let dir = place.path.parent()?;
            let mut others = states(dir).into_iter().rev();
            others.find_map(|p| State::read(&p, &place.key))
        })
    }

    fn read(path: &Path, key: &[u8; 32]) -> Option<State> {
        let file = File::open(path).ok()?;
        let m = file.metadata().ok()?;
        let data = Data::disk(file, m.len());
        let mut start = vec![];
        data.raw(0, START, &mut start)?;
        let mut r = Reader::new(&start);
        if r.raw(8)? != MAGIC {
            return None;
        }
        let end = data.get((r.fixed()?, small(r.fixed()?)?))?;
        let mut r = Reader::new(&end);
        let (relations, files) = (span(&mut r)?, span(&mut r)?);
        if r.raw(32)? != key {
            return None;
        }
        let files = decode_files(&data.get(files)?)?;
        Some(State {
            data,
            files,
            relations,
            id: (m.dev(), m.ino()),
        })
    }

    pub fn relations(&self) -> Option<Relations> {
        Relations::decode(&self.data.get(self.relations)?)
    }
}

/// The states in a directory, the least recently written first.
fn states(dir: &Path) -> Vec<PathBuf> {
    with_extension(dir, "state")
}

/// The files in a directory with an extension, the least recently written first.
fn with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == extension))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort();
    all.into_iter().map(|(_, p)| p).collect()
}

/// Keep only the latest `keep` states of a directory, and no file of a run that was killed: one
/// that still runs has its file locked.
pub(crate) fn prune(dir: &Path, keep: usize) {
    let all = states(dir);
    for p in &all[..all.len().saturating_sub(keep)] {
        let _ = std::fs::remove_file(p);
    }
    for p in with_extension(dir, TEMP) {
        if File::open(&p).is_ok_and(|f| f.try_lock().is_ok()) {
            let _ = std::fs::remove_file(p);
        }
    }
}
