//! Pieces of bytes that a run adds at the end of a file and reads back from anywhere in it,
//! each with a checksum.

use rustc_hash::FxHasher;
use std::fs::File;
use std::hash::Hasher;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where a piece of data starts, and its length.
pub(crate) type Span = (u64, u32);

/// Bytes added at the end and read from anywhere, by any number of threads: a file, or memory
/// when there is nowhere to put one.
pub(crate) enum Data {
    /// Room in the file is taken before it is written, so nobody waits for a writer.
    Disk {
        file: File,
        len: AtomicU64,
    },
    Memory(RwLock<Vec<u8>>),
}

pub(crate) const DAMAGED: &str = "the saved state cannot be read";

/// Bytes of the checksum after each piece. It finds damage, not tampering.
pub(crate) const SUM: usize = 8;

fn checksum(bytes: &[u8]) -> [u8; SUM] {
    let mut h = FxHasher::default();
    h.write(bytes);
    h.finish().to_le_bytes()
}

/// Make a piece of what `bytes` holds.
pub(crate) fn seal(bytes: &mut Vec<u8>) {
    let sum = checksum(bytes);
    bytes.extend(sum);
}

/// Add a piece to others that are written together. Gives where it is among them.
pub(crate) fn pack(all: &mut Vec<u8>, bytes: &[u8]) -> Result<Span, String> {
    let at = all.len() as u64;
    all.extend_from_slice(bytes);
    all.extend(checksum(bytes));
    Ok((at, piece_len(bytes)?))
}

impl Data {
    pub fn disk(file: File, len: u64) -> Data {
        let len = AtomicU64::new(len);
        Data::Disk { file, len }
    }

    pub fn memory() -> Data {
        Data::Memory(RwLock::default())
    }

    pub fn add(&self, bytes: &[u8]) -> Result<Span, String> {
        let mut piece = Vec::with_capacity(bytes.len() + SUM);
        pack(&mut piece, bytes)?;
        self.append_sealed(&piece)
    }

    /// Add a piece that was sealed before.
    pub fn append_sealed(&self, piece: &[u8]) -> Result<Span, String> {
        let len = piece.len().saturating_sub(SUM);
        Ok((self.append(piece)?, piece_len(&piece[..len])?))
    }

    /// Add bytes as they are, and give where they start.
    pub fn append(&self, bytes: &[u8]) -> Result<u64, String> {
        match self {
            Data::Disk { file, len } => {
                let at = len.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                file.write_all_at(bytes, at).map_err(|e| e.to_string())?;
                Ok(at)
            }
            Data::Memory(all) => {
                let mut all = all.write().map_err(|_| "a writer failed")?;
                all.extend_from_slice(bytes);
                Ok((all.len() - bytes.len()) as u64)
            }
        }
    }

    /// Copy a piece of other data to the end.
    pub fn copy(&self, from: &Data, span: Span) -> Result<Span, String> {
        if span.1 == 0 {
            return Ok(span);
        }
        self.add(&from.get(span).ok_or(DAMAGED)?)
    }

    /// A piece, if it is what was added.
    pub fn get(&self, span: Span) -> Option<Vec<u8>> {
        let mut bytes = vec![];
        self.read(span, &mut bytes)?;
        bytes.truncate(span.1 as usize);
        Some(bytes)
    }

    /// The same, in a buffer that serves for many.
    pub fn read<'a>(&self, (at, len): Span, buf: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        self.raw(at, len as usize + SUM, buf)?;
        let (bytes, sum) = buf.split_at_checked(len as usize)?;
        (checksum(bytes) == sum).then_some(bytes)
    }

    /// Fill `out` with the `len` bytes at `at`.
    pub fn raw(&self, at: u64, len: usize, out: &mut Vec<u8>) -> Option<()> {
        match self {
            Data::Disk { file, len: all } => {
                // A damaged length must not be allocated.
                let all = all.load(Ordering::Relaxed);
                (at.checked_add(len as u64)? <= all).then_some(())?;
                out.resize(len, 0);
                file.read_exact_at(out, at).ok()
            }
            Data::Memory(all) => {
                let (at, all) = (usize::try_from(at).ok()?, all.read().ok()?);
                out.clear();
                out.extend_from_slice(all.get(at..at.checked_add(len)?)?);
                Some(())
            }
        }
    }
}

fn piece_len(bytes: &[u8]) -> Result<u32, String> {
    u32::try_from(bytes.len()).map_err(|_| "a result is too large".to_string())
}

/// A file for this run alone: it has no name, so it goes when the run does.
pub(crate) fn scratch(beside: &Path) -> Option<File> {
    let (file, name) = create(beside)?;
    std::fs::remove_file(&name).ok()?;
    Some(file)
}

/// When a file was last written, in nanoseconds on its file system's clock.
pub(crate) fn written(file: &File) -> Option<i64> {
    let m = file.metadata().ok()?;
    Some(m.mtime() * 1_000_000_000 + m.mtime_nsec())
}

/// A new file beside another, under a name nobody has: runs in containers can share a
/// directory and still have one process id. It is locked for as long as it is open.
pub(crate) fn create(beside: &Path) -> Option<(File, PathBuf)> {
    let id = std::process::id();
    let mut names = (0..1000).map(|n| beside.with_extension(format!("{id}-{n}.{TEMP}")));
    names.find_map(|name| {
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&name)
            .ok()?;
        file.try_lock().ok()?;
        Some((file, name))
    })
}

/// Extension of files that are not finished.
pub(crate) const TEMP: &str = "tmp";
