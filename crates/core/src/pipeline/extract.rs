//! Reading and parsing files on every core, handing each result over as soon as it is there.

use crate::facts::{Patterns, may_match};
use crate::pipeline::data::{Data, Span, seal};
use crate::pipeline::store::Links;
use crate::pipeline::tree::{Contents, Entry, Tree};
use grasp_ir::pack::pack_named;
use grasp_ir::{Numbered, Want};
use grasp_link::links::{FileLinks, file_links};
use grasp_link::{A, owners};
use rustc_hash::FxHashSet;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::mpsc::channel;

pub(crate) struct Extract<'a> {
    pub tree: &'a Tree,
    /// How each file's module is named, by file number.
    pub modules: &'a [(String, String)],
    /// The content each file was last read with, when it was.
    pub known: &'a [Option<Vec<u8>>],
    pub want: Want,
    /// The predicates facts are wanted of, and what those have to be.
    pub wanted: &'a FxHashSet<&'static str>,
    pub tests: &'a Patterns,
    /// Whether names have to be resolved across files.
    pub link: bool,
    /// Where to save links, if they are to be.
    pub links: Option<&'a Data>,
    /// Where to put packed IRs.
    pub rests: &'a Data,
}

pub(crate) struct Parsed {
    pub file: usize,
    pub content: Vec<u8>,
    /// None when the content is the known one.
    pub new: Option<New>,
}

pub(crate) struct New {
    pub links: Links,
    pub modules: Vec<(String, Vec<String>)>,
    /// Hashes of the symbols it has links for, sorted.
    pub own: Arc<[u64]>,
    /// What the file's own facts are made from: its IR without the links, packed.
    pub rest: Span,
    pub error: Option<String>,
}

pub(crate) fn threads(jobs: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(jobs.div_ceil(8))
        .max(1)
}

impl Extract<'_> {
    /// Parse the files numbered in `files`, in no particular order.
    pub fn each(
        &self,
        files: Vec<usize>,
        sink: &mut dyn FnMut(Parsed) -> Result<(), String>,
    ) -> Result<(), String> {
        let n = threads(files.len());
        let contents = self.tree.contents(files)?;
        if n == 1 {
            while let Some((i, bytes)) = contents.next(true)? {
                sink(self.one(i, &bytes)?)?;
            }
            return Ok(());
        }
        std::thread::scope(|s| {
            let (tx, rx) = channel();
            for i in 0..n {
                let (tx, contents) = (tx.clone(), &contents);
                s.spawn(move || {
                    let _ = self.work(contents, i == 0, &|r| tx.send(r).is_ok());
                });
            }
            drop(tx);
            rx.into_iter().try_for_each(|r| sink(r?))
        })
    }

    fn work(
        &self,
        contents: &Contents,
        large: bool,
        send: &dyn Fn(Result<Parsed, String>) -> bool,
    ) -> bool {
        loop {
            match contents.next(large) {
                Ok(None) => return true,
                Ok(Some((i, bytes))) => {
                    if !send(self.one(i, &bytes)) {
                        return false;
                    }
                }
                Err(e) => return send(Err(e)),
            }
        }
    }

    fn one(&self, file: usize, bytes: &[u8]) -> Result<Parsed, String> {
        let content = Sha256::digest(bytes).to_vec();
        if self.known[file].as_ref() == Some(&content) {
            return Ok(Parsed {
                file,
                content,
                new: None,
            });
        }
        let mut parsed = self.parse(file, bytes);
        // Most of what a file refers to is in bodies, where few rules look.
        parsed.ir.refs.retain(|r| {
            let of_param = r.ctx == "param" && self.wanted.contains("param_ref");
            of_param || may_match(self.tests, "ref", 2, &A::R(r.ctx))
        });
        let owners = owners(&parsed);
        let links = match self.link {
            true => file_links(&mut parsed, self.wanted),
            false => FileLinks::default(),
        };
        let mut rest = pack_named(&parsed.ir, &parsed.names);
        seal(&mut rest);
        Ok(Parsed {
            file,
            content,
            new: Some(New {
                own: links.entries.iter().map(|e| e.0).collect(),
                links: match self.links {
                    Some(data) => Links::save(data, &links.entries, &owners)?,
                    None => Links::default(),
                },
                modules: links.modules,
                rest: self.rests.append_sealed(&rest)?,
                error: parsed.ir.error,
            }),
        })
    }

    fn parse(&self, file: usize, bytes: &[u8]) -> Numbered {
        let Entry { path, lang, .. } = &self.tree.files[file];
        let (module, root) = &self.modules[file];
        let link = |more: u32| match self.link {
            true => Want(self.want.0 | Want::LINK | more),
            false => Want(self.want.0 & !Want::LINK),
        };
        match lang.unwrap_or_default() {
            "rust" => grasp_rust::read(path, module, root, bytes, link(Want::DEFS)),
            "go" => grasp_go::read(path, module, bytes, link(0)),
            "typescript" => grasp_typescript::read(path, bytes, link(0)),
            "bash" => grasp_bash::read(path, bytes, link(0)),
            _ => grasp_python::read(path, module, bytes, link(0)),
        }
    }
}
