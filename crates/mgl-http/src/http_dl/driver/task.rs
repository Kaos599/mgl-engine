//! One-shot adapter. Each job gets its own store so a second process can
//! resume exactly that job, without restoring or starting unrelated rows.
use super::*;
use sha2::{Digest, Sha256};
use std::fmt;
use tokio_util::sync::CancellationToken;

/// Inputs for a resumable direct HTTP(S) transfer. Serialize only to private
/// storage, as the URL, proxy and headers may all contain credentials.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Request {
    pub url: String,
    /// The exact destination. A different existing file is never overwritten.
    pub output: PathBuf,
    /// An optional private metadata directory for this job.
    pub state_dir: Option<PathBuf>,
    /// Maximum connections, 1..=32. Zero selects the single connection default.
    pub segments: u32,
    /// Sent to the original origin only. Framing and range fields are reserved.
    pub headers: BTreeMap<String, String>,
    pub proxy: Option<String>,
    /// Bytes per second, zero for unlimited.
    pub limit_bps: u64,
    /// Expected lowercase or uppercase hexadecimal SHA-256 before publication.
    pub sha256: Option<String>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("output", &self.output)
            .field("segments", &self.segments)
            .field("limit_bps", &self.limit_bps)
            .finish_non_exhaustive()
    }
}

/// Byte counters sampled from the live Maglev transfer.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("HTTP download stopped")]
    Cancelled,
    #[error("Invalid HTTP request or conflicting headers")]
    Invalid,
    #[error("Output file already exists")]
    Exists,
    #[error("Download state is invalid or does not match this request")]
    InvalidState,
    #[error("Download already has a writer")]
    Busy,
    #[error("Download SHA-256 does not match")]
    Checksum,
    #[error("HTTP download failed ({code}, status {status:?})")]
    Transfer { code: String, status: Option<u16> },
    #[error("Storage failure: {0}")]
    Storage(#[from] io::Error),
}

impl From<EngineError> for Error {
    fn from(e: EngineError) -> Self {
        Self::Transfer {
            code: e.code.as_str().to_owned(),
            status: e.http_status,
        }
    }
}

const NAME: &str = "payload.bin";
const RECEIPT: &str = "published.json";
struct Job {
    dir: PathBuf,
    store: PathBuf,
    output: PathBuf,
    _lock: File,
}

fn private_directory(path: &Path) -> Result<(), Error> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.recursive(true).create(path)?;
    let m = path.symlink_metadata()?;
    if !m.is_dir() {
        return Err(Error::InvalidState);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(Error::InvalidState);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid reads the current process effective user ID.
        if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err(Error::InvalidState);
        }
    }
    Ok(())
}

// Unlike the legacy manager, the one-file adapter has a caller that may
// commit completion in a separate database immediately after Ok(()).
fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    // Windows has no portable equivalent of fsync on a directory handle.
    #[cfg(windows)]
    let _ = path;
    Ok(())
}

fn ensure_root(root: &Path) -> io::Result<()> {
    let mut missing = 0;
    for path in root.ancestors() {
        if path.try_exists()? {
            break;
        }
        missing += 1;
    }
    if missing != 0 {
        std::fs::create_dir_all(root)?;
        // Each new directory entry belongs to its parent.
        for parent in root.ancestors().skip(1).take(missing) {
            sync_directory(parent)?;
        }
    }
    Ok(())
}

impl Job {
    fn open(r: &Request, create: bool) -> Result<Option<Self>, Error> {
        let file_name = r.output.file_name().ok_or(Error::Invalid)?;
        let base = std::path::absolute(&r.output)?;
        let parent = base.parent().ok_or(Error::Invalid)?;
        if create {
            ensure_root(parent)?;
        }
        if !parent.try_exists()? {
            return Ok(None);
        }
        let output = parent.canonicalize()?.join(file_name);
        let mut digest = Sha256::new();
        digest.update(output.as_os_str().as_encoded_bytes());
        digest.update([0]);
        // The destination may be reused across independent persistent queues.
        // Their stage ownership, cancellation and receipts must stay separate.
        if let Some(root) = &r.state_dir {
            if !create && !root.try_exists()? {
                return Ok(None);
            }
            if create {
                ensure_root(&std::path::absolute(root)?)?;
            }
            digest.update(root.canonicalize()?.as_os_str().as_encoded_bytes());
        }
        digest.update([0]);
        digest.update(r.url.as_bytes());
        // Authenticated representations from two users must never share a part.
        for (name, value) in &r.headers {
            digest.update([0]);
            digest.update(name.as_bytes());
            digest.update([0]);
            digest.update(value.as_bytes());
        }
        let key = format!(".mgl-http-{:x}", digest.finalize());
        let dir = output.with_file_name(&key);
        if !create && !dir.try_exists()? {
            return Ok(None);
        }
        private_directory(&dir)?;
        let store = if let Some(path) = &r.state_dir {
            let store = std::path::absolute(path)?.join(&key);
            private_directory(&store)?;
            store.canonicalize()?
        } else {
            dir.clone()
        };
        if dir.to_str().is_none() {
            return Err(Error::Invalid);
        }
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let lock = options.open(dir.join("owner"))?;
        #[cfg(windows)]
        publication::identity(&lock)?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(e) => Error::Storage(e),
        })?;
        Ok(Some(Self {
            dir,
            store,
            output,
            _lock: lock,
        }))
    }

    fn validate(&self) -> Result<(), Error> {
        let path = self.store.join(STORE_FILE);
        if !path.try_exists()? {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let parsed = parse_store(&bytes);
        if parsed.unreadable || parsed.skipped != 0 || parsed.records.len() != 1 {
            return Err(Error::InvalidState);
        }
        let rec = &parsed.records[0];
        if Path::new(&rec.folder) != self.dir
            || (!rec.name.is_empty() && rec.name != NAME)
            || rec.requested_name.as_deref() != Some(NAME)
            || rec.stream.is_some()
            || !rec
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error::InvalidState);
        }
        Ok(())
    }

    fn sync_publication(&self, sync: impl Fn(&Path) -> io::Result<()>) -> Result<(), Error> {
        // A cross-directory rename changes both directories. Persist the new
        // name first. If either flush fails the receipt is left for replay.
        sync(self.output.parent().ok_or(Error::InvalidState)?)?;
        sync(&self.dir)?;
        Ok(())
    }

    fn publish(
        &self,
        found: &Receipt,
        sync: impl Fn(&Path) -> io::Result<()>,
    ) -> Result<(), Error> {
        let from = self.dir.join(NAME);
        let receipt = self.store.join(RECEIPT);
        publication::open_to_sync(&from)?.sync_all()?;
        sync(&self.dir)?;
        sync(self.dir.parent().ok_or(Error::InvalidState)?)?;
        crate::meta::write_atomic(
            &receipt,
            &serde_json::to_vec(found).map_err(|_| Error::InvalidState)?,
        )?;
        // The legacy metadata writer tolerates filesystems without sync.
        // Publication requires the receipt to survive before the move.
        publication::open_to_sync(&receipt)?.sync_all()?;
        sync(&self.store)?;
        sync(self.store.parent().ok_or(Error::InvalidState)?)?;
        crate::moves::rename_no_replace(&from, &self.output)?;
        self.sync_publication(sync)
    }

    fn cleanup(self) -> Result<(), Error> {
        for p in [
            self.store.join(STORE_FILE),
            self.store.join(RECEIPT),
            self.dir.join(NAME),
            part_path(&self.dir, NAME),
            sidecar_path(&self.dir, NAME),
        ] {
            match std::fs::remove_file(p) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        // Retire only our own files. Unknown or externally added entries stay.
        std::fs::remove_file(self.dir.join("owner"))?;
        // Windows defers deletion until the last handle is closed.
        #[cfg(windows)]
        drop(self._lock);
        if self.store != self.dir {
            let _ = std::fs::remove_dir(&self.store);
        }
        let _ = std::fs::remove_dir(&self.dir);
        Ok(())
    }
}

/// Forget a stopped transfer's private data. Never deletes the published file.
pub fn discard(request: &Request) -> Result<(), Error> {
    if let Some(job) = Job::open(request, false)? {
        job.cleanup()?
    }
    Ok(())
}

struct Running(Arc<Downloads>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn scoped_headers(request: &Request) -> Result<HeaderMap, Error> {
    let mut h = HeaderMap::new();
    for (name, value) in &request.headers {
        let k = reqwest::header::HeaderName::try_from(name).map_err(|_| Error::Invalid)?;
        if matches!(
            k.as_str(),
            "accept-encoding"
                | "content-length"
                | "transfer-encoding"
                | "host"
                | "range"
                | "if-range"
                | "connection"
                | "proxy-authorization"
                | "upgrade"
        ) || h.contains_key(&k)
        {
            return Err(Error::Invalid);
        }
        let mut v = HeaderValue::from_str(value).map_err(|_| Error::Invalid)?;
        v.set_sensitive(true);
        h.insert(k, v);
    }
    Ok(h)
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Receipt {
    id: publication::Identity,
    len: u64,
    modified: SystemTime,
}

async fn checked(
    path: &Path,
    sha: Option<&str>,
    stop: &CancellationToken,
) -> Result<Receipt, Error> {
    use tokio::io::AsyncReadExt;
    let f = publication::read_regular(path)?;
    let id = publication::identity(&f)?;
    let meta = f.metadata()?;
    let len = meta.len();
    let modified = meta.modified()?;
    if let Some(expected) = sha {
        let mut f = tokio::fs::File::from_std(f);
        let mut hash = Sha256::new();
        let mut buf = vec![0; 256 * 1024];
        loop {
            if stop.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let n = f.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if !expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())) {
            return Err(Error::Checksum);
        }
    }
    Ok(Receipt { id, len, modified })
}

/// Stop with the token to checkpoint. Call again with the same input to resume.
pub async fn download(
    request: Request,
    stop: CancellationToken,
    progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Result<(), Error> {
    download_with_session(request, stop, progress, Arc::new(Session::default())).await
}

/// Like [download], with the aggregate budget shared by all jobs of a session.
pub async fn download_with_session(
    request: Request,
    stop: CancellationToken,
    progress: impl Fn(Progress) + Send + Sync + 'static,
    session: Arc<Session>,
) -> Result<(), Error> {
    if stop.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let (url, auth) = parse_http_url(&request.url)?;
    let headers = scoped_headers(&request)?;
    if request.segments > 32
        || request
            .sha256
            .as_ref()
            .is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::Invalid);
    }
    // After an interrupted publication even a standalone job may still
    // have a receipt. Never create a job to adopt an unrelated output.
    let existing = request.output.try_exists()?;
    let job = Job::open(&request, !existing)?.ok_or(Error::Exists)?;
    let receipt = job.store.join(RECEIPT);
    if job.output.try_exists()? {
        let saved = std::fs::read(&receipt)
            .ok()
            .and_then(|b| serde_json::from_slice::<Receipt>(&b).ok())
            .ok_or(Error::Exists)?;
        let found = checked(&job.output, request.sha256.as_deref(), &stop).await?;
        if saved != found {
            return Err(Error::Exists);
        }
        crate::file_io(|| job.sync_publication(sync_directory))?;
        if request.state_dir.is_none() {
            job.cleanup()?;
        }
        progress(Progress {
            downloaded: found.len,
            total: Some(found.len),
        });
        return Ok(());
    }
    job.validate()?;
    let running = Running(Downloads::build(
        Handle::current(),
        Some(session),
        &job.store,
        &job.dir,
        request.proxy.clone(),
        Vec::new(),
    ));
    let d = Arc::clone(&running.0);
    let _ = d.scoped_headers.set(Arc::new((url.clone(), headers)));
    let previous = d.inner.lock().records.keys().next().cloned();
    let id = if let Some(id) = previous {
        let state = d
            .update(&id, |r, l| {
                r.url = url.to_string();
                r.link_cut = false;
                l.auth = auth;
                r.down_limit_bps = request.limit_bps;
                if r.state == State::NeedsLink {
                    r.state = State::Queued;
                    r.error = None;
                }
                r.state
            })
            .ok_or(Error::InvalidState)?;
        match state {
            State::Error(_) => {
                d.retry(&id)?;
            }
            State::Paused(_) => {
                d.resume(&id)?;
            }
            State::Queued => d.pump(),
            State::Finished => {}
            _ => return Err(Error::InvalidState),
        }
        id
    } else {
        let options = json!({"name":NAME,"segments":request.segments.max(1),"down_limit_bps":request.limit_bps});
        let added = d.add_inner(&request.url, &options.to_string(), true)?;
        added.id
    };
    let mut interval = tokio::time::interval(Duration::from_millis(100));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let len = loop {
        tokio::select! {
            biased;
            _=stop.cancelled()=> {
                // Shutdown aborts the driver. Wait out any in-progress synchronous
                // write before another process may claim the same checkpoint.
                let turn = d.update(&id, |_, live| live.turn.clone());
                drop(running);
                if let Some(turn) = turn {
                    let _ended = turn.lock().await;
                }
                return Err(Error::Cancelled)
            },
            _=d.transitioned.notified()=>{},
            _=interval.tick()=>{}
        }
        let (state, error, storage_tag, p, name, exited) = d
            .update(&id, |r, live| {
                (
                    r.state,
                    r.error.clone(),
                    r.paused_tag.clone(),
                    Progress {
                        downloaded: r.held,
                        total: r.size,
                    },
                    r.name.clone(),
                    live.task.as_ref().is_some_and(JoinHandle::is_finished),
                )
            })
            .ok_or(Error::InvalidState)?;
        progress(p);
        if exited && matches!(state, State::Downloading | State::Resolving) {
            return Err(Error::InvalidState);
        }
        match state {
            State::Resolving | State::Downloading | State::Verifying | State::Queued => continue,
            State::Finished if name == NAME => break p.total.unwrap_or(p.downloaded),
            State::Paused(PauseReason::Storage) => {
                return Err(storage_failure(storage_tag.as_deref()))
            }
            _ => {
                return Err(Error::Transfer {
                    code: error
                        .as_ref()
                        .map_or_else(|| state_name(state).to_owned(), |e| e.code.clone()),
                    status: error.and_then(|e| e.http_status),
                })
            }
        }
    };
    drop(running);
    let from = job.dir.join(NAME);
    let found = match checked(&from, request.sha256.as_deref(), &stop).await {
        Err(Error::Checksum) => {
            // The driver has reached Finished inside the private directory.
            // Retrying a failed hash must fetch again, not re-read this body.
            job.cleanup()?;
            return Err(Error::Checksum);
        }
        result => result?,
    };
    if found.len != len {
        return Err(Error::InvalidState);
    }
    if stop.is_cancelled() {
        return Err(Error::Cancelled);
    }
    crate::file_io(|| job.publish(&found, sync_directory))?;
    if request.state_dir.is_none() {
        job.cleanup()?;
    }
    Ok(())
}

// Storage holds are resumable in the manager. The standalone caller
// needs the cause in order to resolve it before another invocation.
fn storage_failure(tag: Option<&str>) -> Error {
    let code = match tag {
        Some(crate::scheduler::HEALTH_STORAGE_UNAVAILABLE) => ErrorCode::StorageUnavailable,
        _ => ErrorCode::DiskFull,
    };
    Error::Transfer {
        code: code.as_str().to_owned(),
        status: None,
    }
}

#[test]
fn distinguish_full_volume_from_unavailable_storage() {
    for (tag, expected) in [
        ("storage_full", "DISK_FULL"),
        ("storage_unavailable", "STORAGE_UNAVAILABLE"),
    ] {
        assert!(matches!(storage_failure(Some(tag)),
            Error::Transfer { code, status: None } if code == expected));
    }
}

#[cfg(all(test, unix))]
mod durability_tests {
    use super::*;

    #[tokio::test]
    async fn failed_publication_barriers_preserve_staging_or_replay_receipt() {
        for standalone in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let request = Request {
                url: "https://example.invalid/test".into(),
                output: root.path().join("subdir/nested/artifact"),
                state_dir: (!standalone).then(|| root.path().join("private/queue")),
                ..Request::default()
            };
            let job = Job::open(&request, true).unwrap().unwrap();
            let staged = job.dir.join(NAME);
            let receipt = job.store.join(RECEIPT);
            std::fs::write(&staged, b"complete").unwrap();
            let stop = CancellationToken::new();
            let found = checked(&staged, None, &stop).await.unwrap();

            let first = job.publish(&found, |path| {
                if path == job.store && receipt.exists() {
                    return Err(io::Error::other("receipt directory sync failed"));
                }
                sync_directory(path)
            });
            assert!(matches!(first, Err(Error::Storage(_))));
            assert!(staged.exists() && !job.output.exists());

            let second = job.publish(&found, |path| {
                if job.output.exists() && Some(path) == job.output.parent() {
                    return Err(io::Error::other("output directory sync failed"));
                }
                sync_directory(path)
            });
            assert!(matches!(second, Err(Error::Storage(_))));
            assert!(job.output.exists() && !staged.exists() && receipt.exists());
            drop(job);
            download(request.clone(), stop, |_| {}).await.unwrap();
            assert_eq!(std::fs::read(&request.output).unwrap(), b"complete");
            assert_eq!(receipt.exists(), !standalone);
        }
    }
}
