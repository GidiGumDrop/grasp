//! The files of a working tree or of a git revision: which there are, a stamp each to tell
//! whether one changed, and their contents one at a time.

use crate::source::{self, Blobs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct Entry {
    pub path: String,
    /// Differs when the content does. Empty when it cannot tell.
    pub stamp: Vec<u8>,
    /// None for a manifest.
    pub lang: Option<&'static str>,
    size: u64,
}

pub(crate) struct Tree {
    root: PathBuf,
    git: bool,
    /// By path.
    pub files: Vec<Entry>,
}

impl Tree {
    pub fn disk(root: &Path, exclude: &[String]) -> Tree {
        let files = source::stamps(root, exclude)
            .into_iter()
            .map(|(path, s)| Entry {
                path,
                stamp: [s.mtime as u64, s.ctime as u64, s.size, s.inode]
                    .iter()
                    .flat_map(|n| n.to_le_bytes())
                    .collect(),
                lang: s.lang,
                size: s.size,
            })
            .collect();
        Tree {
            root: root.to_path_buf(),
            git: false,
            files,
        }
    }

    /// The tree at `rev`, where a file's stamp is its blob's name: that is all git needs to give
    /// the content, and equal names mean equal contents.
    pub fn git(root: &Path, rev: &str, exclude: &[String]) -> Result<Tree, String> {
        let mut files: Vec<Entry> = source::blobs(root, rev, exclude)?
            .into_iter()
            .map(|b| Entry {
                path: b.path,
                stamp: b.name,
                lang: b.lang,
                size: 0,
            })
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Tree {
            root: root.to_path_buf(),
            git: true,
            files,
        })
    }

    /// A stamp says nothing when the file changed as late as `now`, a time on the same clock:
    /// a write in the same tick would leave it as it is.
    pub fn distrust_since(&mut self, now: i64) {
        const TICK: i64 = 20_000_000;
        if self.git {
            return;
        }
        for f in &mut self.files {
            let ctime = f.stamp.get(8..16).and_then(|b| b.try_into().ok());
            if ctime.map_or(0, i64::from_le_bytes) >= now.saturating_sub(TICK) {
                f.stamp.clear();
            }
        }
    }

    pub fn read(&self, i: usize) -> Result<Vec<u8>, String> {
        if !self.git {
            return source::read(&self.root, &self.files[i].path);
        }
        let next = self.contents(vec![i])?.next(true)?;
        Ok(next.map_or(vec![], |(_, bytes)| bytes))
    }

    /// The contents of the files numbered in `want`, handed out to whichever thread asks next.
    pub fn contents(&self, mut want: Vec<usize>) -> Result<Contents<'_>, String> {
        want.sort_by_key(|&i| std::cmp::Reverse(self.files[i].size));
        let git = match self.git && !want.is_empty() {
            true => {
                let names = want.iter().map(|&i| &self.files[i].stamp[..]);
                Some(Mutex::new(Blobs::ask(&self.root, names)?))
            }
            false => None,
        };
        Ok(Contents {
            tree: self,
            want,
            taken: AtomicUsize::new(0),
            ends: Default::default(),
            git,
        })
    }
}

pub(crate) struct Contents<'t> {
    tree: &'t Tree,
    /// The largest first.
    want: Vec<usize>,
    /// How many were handed out, and how many of those from either end.
    taken: AtomicUsize,
    ends: [AtomicUsize; 2],
    git: Option<Mutex<Blobs>>,
}

impl Contents<'_> {
    /// The next file. One thread should ask for large ones and the others for small ones: a
    /// large file takes much memory to parse, and with several at once that adds up. They meet
    /// in the middle, so that no large file is left to a single thread at the end.
    pub fn next(&self, large: bool) -> Result<Option<(usize, Vec<u8>)>, String> {
        let take = || {
            let last = self.want.len().checked_sub(1)?;
            if self.taken.fetch_add(1, Ordering::Relaxed) > last {
                return None;
            }
            // Which are of no known size, git gives in the order it was asked.
            let large = large || self.git.is_some();
            let n = self.ends[usize::from(large)].fetch_add(1, Ordering::Relaxed);
            Some(self.want[if large { n } else { last - n }])
        };
        let Some(git) = &self.git else {
            let read = |i: usize| source::read(&self.tree.root, &self.tree.files[i].path);
            return take().map(|i| Ok((i, read(i)?))).transpose();
        };
        // git answers in the order it was asked: number and content are taken together.
        let mut blobs = git.lock().map_err(|_| "git cat-file: a reader failed")?;
        take().map(|i| Ok((i, blobs.next()?))).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_as_late_as_the_check_is_not_trusted() {
        let entry = |ctime: i64| Entry {
            path: ctime.to_string(),
            stamp: [0, ctime, 1, 2]
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .collect(),
            lang: None,
            size: 1,
        };
        let now = 1_000_000_000;
        let mut tree = Tree {
            root: PathBuf::new(),
            git: false,
            files: vec![entry(1), entry(now - 1), entry(now), entry(now + 1)],
        };
        tree.distrust_since(now);
        let trusted: Vec<bool> = tree.files.iter().map(|f| !f.stamp.is_empty()).collect();
        assert_eq!(trusted, [true, false, false, false]);
    }

    #[test]
    fn both_ends_hand_out_every_file_once() {
        let sizes = [3, 9, 1, 7, 5];
        let tree = Tree {
            root: PathBuf::from("no-such-directory"),
            git: false,
            files: sizes
                .iter()
                .map(|&size| Entry {
                    path: size.to_string(),
                    stamp: vec![],
                    lang: None,
                    size,
                })
                .collect(),
        };
        let order = |asks: &[bool]| -> Vec<u64> {
            let contents = tree.contents((0..sizes.len()).collect()).unwrap();
            asks.iter()
                .filter_map(|&large| contents.next(large).unwrap())
                .map(|(i, _)| sizes[i])
                .collect()
        };
        assert_eq!(order(&[true; 7]), [9, 7, 5, 3, 1]);
        assert_eq!(order(&[false; 7]), [1, 3, 5, 7, 9]);
        assert_eq!(
            order(&[true, false, false, true, false, true, false]),
            [9, 1, 3, 7, 5]
        );
        assert!(
            tree.contents(vec![])
                .unwrap()
                .next(false)
                .unwrap()
                .is_none()
        );
    }
}
