use std::io::Write;
use std::path::{Path, PathBuf};
/// Do not guess an identity if the operating system cannot supply one.
pub(crate) fn backup_instance_id() -> Option<String> {
    crate::transfer_instance::new()
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    stage_atomic(path, bytes)?.commit()
}

/// The first half of `write_atomic`: the bytes are in a temp file next to `path` and flushed to the disk, but `path` is
/// untouched until `commit`. The flush is the slow part (it waits for the flash storage), so a caller that must decide
/// under a lock whether the file may still be written stages first, with no lock held, and only renames under it.
/// Dropped without a commit, the temp file is removed.
pub fn stage_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<Staged> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A name of its own per write: two writers on one temp file truncate each other's bytes before the rename.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.{n}.tmp", std::process::id()));
    let staged = Staged {
        tmp: Some(PathBuf::from(tmp)),
        path: path.to_path_buf(),
    };
    {
        let tmp = staged.tmp.as_deref().unwrap_or(path);
        let mut f = std::fs::File::create_new(tmp)?;
        f.write_all(bytes)?;
        // Where nothing can be synced, a power cut can leave this file empty. Its reader then takes it as missing.
        ask_sync(|| f.sync_all())?;
    }
    Ok(staged)
}

/// What a sync came to (`ask_sync`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synced {
    OnStorage,
    /// The file system has no sync, so nothing is known: the bytes may be on storage or not.
    NoSyncHere,
}

/// Runs a sync, and tells a file system that has none from a card that lost bytes. The first answers every time with
/// EINVAL, ENOSYS or EOPNOTSUPP and has dropped nothing. A lost write can give the same code, but it is told only once.
/// So such an answer is asked for again at once: only the same kind again means that nothing can be synced here.
pub fn ask_sync(sync: impl Fn() -> std::io::Result<()>) -> std::io::Result<Synced> {
    let refused = |e: &std::io::Error| matches!(e.raw_os_error(), Some(22 | 38 | 95));
    match sync() {
        Ok(()) => Ok(Synced::OnStorage),
        Err(e) if refused(&e) => match sync() {
            Err(again) if refused(&again) => Ok(Synced::NoSyncHere),
            _ => Err(e),
        },
        Err(e) => Err(e),
    }
}

/// A file written and flushed under a temp name by `stage_atomic`, waiting for its rename.
pub struct Staged {
    tmp: Option<PathBuf>,
    path: PathBuf,
}

impl Staged {
    /// Puts the staged bytes in place. A rename only, so it is quick enough to do under a lock.
    pub fn commit(mut self) -> std::io::Result<()> {
        match self.tmp.take() {
            Some(tmp) => {
                let renamed = std::fs::rename(&tmp, &self.path);
                if renamed.is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
                renamed
            }
            None => Ok(()),
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(tmp) = self.tmp.take() {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

/// The file a temp name of `stage_atomic` (`<file>.<process>.<count>.tmp`) was written for, or None for any other name.
pub fn staged_for(name: &str) -> Option<&str> {
    let rest = name.strip_suffix(".tmp")?;
    let (rest, count) = rest.rsplit_once('.')?;
    let (file, process) = rest.rsplit_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(count) && digits(process) && !file.is_empty()).then_some(file)
}

/// many went.
pub fn sweep_old_files(
    dir: &Path,
    min_age: std::time::Duration,
    matches: impl Fn(&str) -> bool,
) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if !matches(name) {
            continue;
        }
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= min_age);
        if old && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}
