use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Creates (or reuses) `dir` and checks that a file can be written there.
pub fn probe_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(".maglev-write-test-{}-{seq}", std::process::id()));
    {
        let mut f = std::fs::File::create_new(&probe)?;
        f.write_all(b"x")?;
    }
    match std::fs::remove_file(&probe) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Resolves `<base>/<type_folder>`, checking that a file can be created there.
/// Non-ENOSPC errors (e.g. permission denied or a regular file in the way) fall back cleanly
/// to `<base>` with `sort_fallback = true`. ENOSPC propagates so storage-full isn't masked.
pub fn resolve_type_subfolder(
    base: &Path,
    type_folder: &str,
) -> std::io::Result<(PathBuf, Option<String>, bool)> {
    let clean = crate::config::clean_folder_name(type_folder);
    if clean.is_empty() {
        return Ok((base.to_path_buf(), None, false));
    }
    let candidate = base.join(&clean);
    match probe_writable(&candidate) {
        Ok(()) => Ok((candidate, Some(clean), false)),
        Err(e) if matches!(e.raw_os_error(), Some(28) | Some(122)) => Err(e),
        Err(_) => Ok((base.to_path_buf(), Some(clean), true)),
    }
}

/// `resolve_type_subfolder` for a file that also belongs in a folder of its own (a playlist or album): resolves
/// `<base>/<type_folder>/<inner>`, or `<base>/<inner>` when `type_folder` is empty. The returned name is the path
/// below `base` (`Videos/Mix`), which is also what a copy into a picked folder uses. Falls back to `<base>` the same way.
pub fn resolve_type_subfolder_in(
    base: &Path,
    type_folder: &str,
    inner: Option<&str>,
) -> std::io::Result<(PathBuf, Option<String>, bool)> {
    let inner = inner
        .map(crate::config::clean_folder_name)
        .filter(|s| !s.is_empty());
    let Some(inner) = inner else {
        return resolve_type_subfolder(base, type_folder);
    };
    let outer = crate::config::clean_folder_name(type_folder);
    if outer.is_empty() {
        return resolve_type_subfolder(base, &inner);
    }
    let candidate = base.join(&outer).join(&inner);
    let rel = format!("{outer}/{inner}");
    match probe_writable(&candidate) {
        Ok(()) => Ok((candidate, Some(rel), false)),
        Err(e) if matches!(e.raw_os_error(), Some(28) | Some(122)) => Err(e),
        Err(_) => Ok((base.to_path_buf(), Some(rel), true)),
    }
}
