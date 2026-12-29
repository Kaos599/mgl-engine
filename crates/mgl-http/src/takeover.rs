#[cfg(windows)]
use crate::moves::ExactRead;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
/// The suffix of a take-over copy. The leading dot keeps it out of galleries while it is incomplete.
pub const TEMP_SUFFIX: &str = ".maglev-take";
/// How much of each end of the file is read again before the original is deleted: a file rewritten in place within
/// the same second keeps its size and date, and these bytes catch that.
const ENDS_LEN: u64 = 1024 * 1024;
/// Free space kept on top of the file being copied, so the copy never fills the phone to the last byte.
pub const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// What Kotlin does through the document provider for a take-over. Paths are absolute.
pub trait ProviderIo {
    /// Opens the file read-only through the folder grant. None when it can't.
    fn open(&mut self, path: &str) -> Option<File>;
    /// Deletes the file through the folder grant. True when it is gone.
    fn delete(&mut self, path: &str) -> bool;
}

/// The temporary copy of `real` for the run tagged `tag` (from its download or torrent id, so two runs never share
/// one): a hidden file next to it.
pub fn temp_path(real: &Path, tag: &str) -> PathBuf {
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tag = if tag.is_empty() {
        String::new()
    } else {
        format!(".{tag}")
    };
    real.with_file_name(format!(".{name}{tag}{TEMP_SUFFIX}"))
}

/// A short tag for temporary names from a download or torrent id: its last 10 letters and digits, enough to tell
/// runs apart without making a long file name longer.
pub fn run_tag(id: &str) -> String {
    let chars: Vec<char> = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    chars[chars.len().saturating_sub(10)..].iter().collect()
}

/// Ids and real paths a take-over is working on, across every run in this process.
static BUSY: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Holds keys in `BUSY` until dropped.
#[derive(Debug)]
pub struct Claim(Vec<String>);

/// The claim key of a file: one name for one file, however the caller spelled its folder. The deepest folder on the
/// way that exists is resolved (symlinks, `.`, `..`), Android's other names for shared storage (`/sdcard`,
/// `/data/media/0`) become `/storage/emulated/0`, and trailing slashes go. Without this a take-over given
/// `/sdcard/Download/a` and an add given `/storage/emulated/0/Download/a` would each claim the same file.
pub fn claim_key(path: &Path) -> String {
    // The file itself is never resolved: a symlink at its name is a file of its own to librqbit's rename.
    let (mut base, mut rest) = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => (parent.to_path_buf(), vec![name.to_os_string()]),
        _ => (path.to_path_buf(), Vec::new()),
    };
    let resolved = loop {
        if let Ok(real) = base.canonicalize() {
            break Some(real);
        }
        match (base.file_name().map(|n| n.to_os_string()), base.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                base = parent.to_path_buf();
            }
            _ => break None,
        }
    };
    let full = match resolved {
        Some(mut real) => {
            real.extend(rest.iter().rev());
            real
        }
        None => path.to_path_buf(),
    };
    let mut key = full.to_string_lossy().into_owned();
    for alias in ["/sdcard", "/data/media/0"] {
        if key == alias || key.starts_with(&format!("{alias}/")) {
            key = format!("/storage/emulated/0{}", &key[alias.len()..]);
            break;
        }
    }
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    key
}

/// Claims every key, or none when one is already claimed: two runs on one file would each delete what the other
/// still needs.
pub fn claim(keys: Vec<String>) -> Option<Claim> {
    let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if keys.iter().any(|k| busy.contains(k)) {
        return None;
    }
    busy.extend(keys.iter().cloned());
    Some(Claim(keys))
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        for k in &self.0 {
            busy.remove(k);
        }
    }
}

/// The size and modified time of a file, as saved when its copy starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Stamp {
    pub size: u64,
    pub mtime_s: i64,
    pub mtime_ns: i64,
}

impl Stamp {
    pub fn of(file: &File) -> io::Result<Stamp> {
        let m = file.metadata()?;
        let ts = m
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?;
        Ok(Stamp {
            size: m.len(),
            mtime_s: ts.as_secs() as i64,
            mtime_ns: i64::from(ts.subsec_nanos()),
        })
    }
}

/// True when `fresh` (the original, opened again) still is the file that was copied into `temp`: same size and date
/// as when the copy started, and the same first and last MiB.
pub fn unchanged(stamp: &Stamp, fresh: &File, temp: &Path) -> bool {
    let Ok(now) = Stamp::of(fresh) else {
        return false;
    };
    let Ok(copy) = File::open(temp) else {
        return false;
    };
    if now != *stamp || copy.metadata().map(|m| m.len()).ok() != Some(stamp.size) {
        return false;
    }
    let n = stamp.size.min(ENDS_LEN);
    let same = |at: u64| {
        let (mut x, mut y) = (vec![0u8; n as usize], vec![0u8; n as usize]);
        fresh.read_exact_at(&mut x, at).is_ok() && copy.read_exact_at(&mut y, at).is_ok() && x == y
    };
    same(0) && same(stamp.size - n)
}

/// Renames `from` to `to` only while nothing is at `to`: the other app may have made the file again, and a plain
/// rename would replace it. Fails with `AlreadyExists` then.
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    crate::moves::rename_no_replace(from, to)
}
