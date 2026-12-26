//! Autonomous-loop hardening: benchmarked CLI profiles, baseline modes, RSS memory guard,
//! and SHA-256 lockfile verification for `.grasp/` rules and baseline.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Presets balancing inner-loop speed, memory safety, and strictness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Fast,
    Balanced,
    Strict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaselineMode {
    Warn,
    Error,
    Ignore,
    Ratchet,
}

impl Profile {
    pub fn parse(s: &str) -> Result<Profile, String> {
        match s {
            "fast" => Ok(Profile::Fast),
            "balanced" => Ok(Profile::Balanced),
            "strict" => Ok(Profile::Strict),
            _ => Err(format!(
                "unknown profile `{s}` (expected fast, balanced, or strict)"
            )),
        }
    }

    pub fn default_baseline(self) -> BaselineMode {
        match self {
            Profile::Fast | Profile::Balanced => BaselineMode::Ratchet,
            Profile::Strict => BaselineMode::Error,
        }
    }

    pub fn default_memory_mb(self) -> Option<usize> {
        match self {
            Profile::Fast => Some(512),
            Profile::Balanced => Some(2048),
            Profile::Strict => Some(3500),
        }
    }

    pub fn verify_lock(self) -> bool {
        matches!(self, Profile::Strict)
    }

    pub fn block_on_unknown(self) -> bool {
        matches!(self, Profile::Strict)
    }
}

impl BaselineMode {
    pub fn parse(s: &str) -> Result<BaselineMode, String> {
        match s {
            "warn" => Ok(BaselineMode::Warn),
            "error" | "strict" => Ok(BaselineMode::Error),
            "ignore" => Ok(BaselineMode::Ignore),
            "ratchet" => Ok(BaselineMode::Ratchet),
            _ => Err(format!(
                "unknown baseline mode `{s}` (expected warn, error, ignore, or ratchet)"
            )),
        }
    }
}

/// Current process resident set size (RSS) in MiB on Linux, which gives it in KiB whatever the
/// size of a page.
pub fn rss_mb() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let rss = text.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kib: usize = rss.split_whitespace().next()?.parse().ok()?;
    Some(kib / 1024)
}

/// Check the process RSS against `limit_mb`, returning an error if exceeded.
pub fn check_memory(limit_mb: Option<usize>) -> Result<(), String> {
    let Some(limit) = limit_mb else {
        return Ok(());
    };
    if let Some(used) = rss_mb()
        && used > limit
    {
        return Err(format!(
            "memory cap exceeded: using {used} MB (limit {limit} MB)"
        ));
    }
    Ok(())
}

fn rule_files(dir: &Path) -> Vec<(String, PathBuf)> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == "fixtures" {
                continue;
            }
            let Ok(ft) = e.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            let next = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if ft.is_dir() {
                walk(&p, &next, out);
            } else if name.ends_with(".lp") {
                out.push((next, p));
            }
        }
    }
    let mut out = vec![];
    walk(dir, "", &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Bytes as lowercase hexadecimal, two digits each.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Compute a deterministic SHA-256 hex digest over all `.lp` rule files and `baseline.lp`.
pub fn rules_digest(dir: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    for (rel, path) in rule_files(dir) {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        h.update(rel.as_bytes());
        h.update([0u8]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
        h.update([0xffu8]);
    }
    Ok(hex(&h.finalize()))
}

pub fn write_lock(dir: &Path) -> Result<(PathBuf, String), String> {
    let digest = rules_digest(dir)?;
    let path = dir.join("rules.sha256");
    std::fs::write(&path, format!("{digest}\n")).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, digest))
}

pub fn verify_lock(dir: &Path, expected: Option<&str>) -> Result<(), String> {
    let want = match expected {
        Some(h) => h.trim().to_ascii_lowercase(),
        None => {
            let p = dir.join("rules.sha256");
            std::fs::read_to_string(&p)
                .map_err(|_| format!("missing rules lockfile {}; run `grasp lock`", p.display()))?
                .trim()
                .to_string()
        }
    };
    let got = rules_digest(dir)?;
    if got != want {
        return Err(format!(
            "rules integrity check failed: expected {want}, got {got}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_written_as_other_tools_write_them() {
        // The example of FIPS 180-4, and bytes that need a leading zero.
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hex(&[0, 1, 0x0f, 0xff]), "00010fff");
    }

    #[test]
    fn lock_detects_tampering() {
        let dir = std::env::temp_dir().join(format!("grasp-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.lp"), "rule(\"r\", error).\n").unwrap();
        let (_, hash) = write_lock(&dir).unwrap();
        assert!(verify_lock(&dir, None).is_ok());
        assert!(verify_lock(&dir, Some(&hash)).is_ok());
        std::fs::write(dir.join("a.lp"), "rule(\"r\", warn).\n").unwrap();
        assert!(verify_lock(&dir, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the loader reads, the digest covers, wherever it is.
    #[test]
    fn every_rule_that_is_read_is_locked() {
        let dir = std::env::temp_dir().join(format!("grasp-lock-all-{}", std::process::id()));
        for place in ["rules.sha256", "sub", ".hidden"] {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(place)).unwrap();
            std::fs::write(dir.join("a.lp"), "p(1).\n").unwrap();
            let before = rules_digest(&dir).unwrap();
            std::fs::write(dir.join(place).join("b.lp"), "p(2).\n").unwrap();
            assert_eq!(crate::source::rule_files(&dir).unwrap().len(), 2, "{place}");
            assert!(verify_lock(&dir, Some(&before)).is_err(), "{place}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
