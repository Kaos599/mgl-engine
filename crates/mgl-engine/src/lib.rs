//! Durable, single-owner transfers. Open the same private state directory in each
//! client. Enqueue from any client, then drive [Engine::run] from one Tokio runtime.
//! Control operations commit intent before returning. Wait for [Job::active] to
//! become false before moving files. A lagged subscriber can reload [Engine::list].
#[cfg(feature = "debrid")]
pub use mgl_debrid as debrid;
#[cfg(feature = "feeds")]
pub use mgl_feeds as feeds;
#[cfg(feature = "http")]
pub use mgl_http as http;
#[cfg(feature = "links")]
pub use mgl_http::http_dl::share_link as links;
#[cfg(any(feature = "media", feature = "subtitles"))]
pub use mgl_media as media;
pub use mgl_policy as policy;
#[cfg(feature = "search")]
pub use mgl_search as search;
#[cfg(feature = "sniffer")]
pub use mgl_sniffer as sniffer;
#[cfg(feature = "streaming")]
pub use mgl_streaming as streaming;
#[cfg(feature = "torrent")]
pub use mgl_torrent as torrent;
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::broadcast;
pub use tokio_util::sync::CancellationToken;
mod worker;

#[cfg(not(any(feature = "http", feature = "torrent")))]
compile_error!("Select http, torrent or both");

pub type Id = i64;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("another worker owns the queue")]
    Busy,
    #[error("unknown job")]
    Missing,
    #[error("operation is invalid for this state")]
    InvalidState,
    #[error("destination is already reserved")]
    Conflict,
    #[error("invalid configuration or path")]
    InvalidInput,
    #[error("verification failed")]
    Integrity,
    #[error("unsupported queue schema or protocol")]
    Unsupported,
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    #[error("queue database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("invalid queue record")]
    Record(#[from] serde_json::Error),
    #[error("transfer task stopped unexpectedly")]
    Worker,
    #[error("HTTP transfer failed")]
    Http,
    #[error("HTTP transfer failed ({0})")]
    HttpStatus(String),
    #[error("BitTorrent transfer failed")]
    Torrent,
    #[error("inconsistent queue record")]
    Corrupt,
}
impl Error {
    pub fn code(&self) -> &str {
        match self {
            Self::Busy => "busy",
            Self::Missing => "missing",
            Self::InvalidState => "invalid_state",
            Self::Conflict => "conflict",
            Self::InvalidInput => "invalid_input",
            Self::Integrity => "integrity",
            Self::Unsupported => "unsupported",
            Self::Io(_) => "io",
            Self::Database(_) => "database",
            Self::Record(_) => "record",
            Self::Worker => "worker",
            Self::Http => "http",
            Self::HttpStatus(code) => code,
            Self::Torrent => "torrent",
            Self::Corrupt => "corrupt",
        }
    }
}

/// Stored privately. URLs, headers and proxies can contain secrets.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "protocol", rename_all = "snake_case")]
pub enum Request {
    #[cfg(feature = "http")]
    Http(http::Request),
    #[cfg(feature = "torrent")]
    Torrent {
        source: String,
        output: PathBuf,
        options: torrent::Options,
    },
}

// Old queue owners claim only "torrent". Their Options decoder ignores new
// fields, so a legacy worker must never claim a job that requires seed limits.
#[cfg(feature = "torrent")]
fn torrent_protocol(options: &torrent::Options) -> &'static str {
    if options.seed_ratio_limit > 0.0 || options.seed_time_limit_mins > 0 {
        "torrent_limited"
    } else {
        "torrent"
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Schedule {
    /// Higher priorities run first. FIFO breaks ties.
    pub priority: i32,
    /// Earliest start as Unix seconds. Zero means immediately.
    pub not_before: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub parallelism: u16,
    /// Shared limit, in bytes per second. Zero means unlimited.
    pub download_bps: u32,
    pub upload_bps: u32,
    /// A host policy hold. Restoring connectivity never resumes user-paused jobs.
    pub offline: bool,
}
/// Atomic partial change. Absent fields retain the latest committed value.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ConfigPatch {
    pub parallelism: Option<u16>,
    pub download_bps: Option<u32>,
    pub upload_bps: Option<u32>,
    pub offline: Option<bool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            parallelism: 2,
            download_bps: 0,
            upload_bps: 0,
            offline: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Queued,
    Running,
    Paused,
    Cancelled,
    Complete,
    Failed,
}

/// Public view. Does not include the source or request headers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: Id,
    pub protocol: String,
    pub output: PathBuf,
    pub state: State,
    /// True while the worker still owns this job, including draining a pause.
    pub active: bool,
    pub priority: i32,
    pub not_before: u64,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub uploaded: u64,
    pub error: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct Stats {
    pub jobs: usize,
    pub active: usize,
    pub complete: usize,
    pub failed: usize,
    pub downloaded: u64,
    pub uploaded: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    Changed(Job),
    Removed(Id),
    Configured(Config),
}

#[derive(Clone)]
pub struct Engine {
    db: Arc<Mutex<Connection>>,
    dir: Arc<PathBuf>,
    events: broadcast::Sender<Event>,
}

const COLUMNS: &str =
    "id,protocol,output,state,active,priority,not_before,downloaded,total,uploaded,error";
fn job(row: &rusqlite::Row<'_>) -> rusqlite::Result<Job> {
    let state = match row.get::<_, String>(3)?.as_str() {
        "queued" => State::Queued,
        "running" => State::Running,
        "paused" => State::Paused,
        "cancelled" => State::Cancelled,
        "complete" => State::Complete,
        "failed" => State::Failed,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Job {
        id: row.get(0)?,
        protocol: match row.get::<_, String>(1)? {
            p if p == "torrent_limited" => "torrent".to_owned(),
            p => p,
        },
        output: PathBuf::from(row.get::<_, String>(2)?),
        state,
        active: row.get(4)?,
        priority: row.get(5)?,
        not_before: row.get(6)?,
        downloaded: row.get(7)?,
        total: row.get(8)?,
        uploaded: row.get(9)?,
        error: row.get(10)?,
    })
}
fn private_dir(path: &Path) -> Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(Error::InvalidInput);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(path)?;
        // SAFETY: geteuid takes no arguments and has no failure case.
        if meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } {
            return Err(Error::InvalidInput);
        }
    }
    Ok(path.canonicalize()?)
}
// Apple and Windows filesystems commonly alias case and composition variants.
// Prefer a false conflict on case-sensitive volumes over two writers.
#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
fn reservation_key(path: &Path) -> Result<PathBuf> {
    let value = path.to_str().ok_or(Error::InvalidInput)?.to_uppercase();
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    Ok(nfc.normalize(&value).into_owned().into())
}
impl Engine {
    /// Use a dedicated local directory, private to the user (Unix mode 0700).
    /// SQLite transactions and an OS lock coordinate independent client processes.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = private_dir(dir.as_ref())?;
        if ["queue.sqlite3", "worker.lock"]
            .iter()
            .any(|name| dir.join(name).is_symlink())
        {
            return Err(Error::InvalidInput);
        }
        let mut db = Connection::open(dir.join("queue.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;")?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match tx.query_row("PRAGMA user_version",[],|r|r.get::<_,u32>(0))? {
            0=>tx.execute_batch("CREATE TABLE settings (id INTEGER PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO settings VALUES(1,'{}');
                CREATE TABLE jobs(
                id INTEGER PRIMARY KEY AUTOINCREMENT, protocol TEXT NOT NULL,
                output TEXT NOT NULL UNIQUE, request TEXT NOT NULL, checksum BLOB NOT NULL,
                state TEXT NOT NULL DEFAULT 'queued', active INTEGER NOT NULL DEFAULT 0,
                priority INTEGER NOT NULL, not_before INTEGER NOT NULL,
                downloaded INTEGER NOT NULL DEFAULT 0,total INTEGER,uploaded INTEGER NOT NULL DEFAULT 0,
                error TEXT, digest TEXT);
                CREATE INDEX ready ON jobs(state, active, priority DESC, id);
                PRAGMA user_version=1;")?,
            1=>{},
            _=>return Err(Error::Unsupported)
        }
        tx.commit()?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            dir: Arc::new(dir),
            events: broadcast::channel(256).0,
        })
    }

    fn ownership(&self) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("worker.lock"))?;
        file.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        Ok(file)
    }
    /// Events are process-local to clones of this handle. Use status for other processes.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
    fn emit(&self, id: Id) {
        if self.events.receiver_count() > 0
            && let Ok(snapshot) = self.status(id)
        {
            let _ = self.events.send(Event::Changed(snapshot));
        }
    }
    pub fn config(&self) -> Result<Config> {
        Self::read_config(&self.db.lock())
    }
    fn read_config(db: &Connection) -> Result<Config> {
        let data: String =
            db.query_row("SELECT value FROM settings WHERE id=1", [], |r| r.get(0))?;
        let config: Config = serde_json::from_str(&data)?;
        Self::validate(config)?;
        Ok(config)
    }
    fn validate(config: Config) -> Result<()> {
        if !(1..=64).contains(&config.parallelism)
            || [config.download_bps, config.upload_bps]
                .into_iter()
                .any(|rate| rate != 0 && rate < u32::from(config.parallelism))
        {
            return Err(Error::InvalidInput);
        }
        Ok(())
    }
    /// Update independent fields without losing a concurrent offline hold.
    pub fn update_config(&self, patch: ConfigPatch) -> Result<Config> {
        let mut db = self.db.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = Self::read_config(&tx)?;
        let next = Config {
            parallelism: patch.parallelism.unwrap_or(current.parallelism),
            download_bps: patch.download_bps.unwrap_or(current.download_bps),
            upload_bps: patch.upload_bps.unwrap_or(current.upload_bps),
            offline: patch.offline.unwrap_or(current.offline),
        };
        Self::validate(next)?;
        tx.execute(
            "UPDATE settings SET value=?1 WHERE id=1",
            [serde_json::to_string(&next)?],
        )?;
        tx.commit()?;
        drop(db);
        let _ = self.events.send(Event::Configured(next));
        Ok(next)
    }

    /// Replace every setting. Use update_config for partial changes.
    pub fn configure(&self, config: Config) -> Result<()> {
        Self::validate(config)?;
        self.db.lock().execute(
            "UPDATE settings SET value=?1 WHERE id=1",
            [serde_json::to_string(&config)?],
        )?;
        let _ = self.events.send(Event::Configured(config));
        Ok(())
    }

    /// Reserve the final file (HTTP) or a dedicated directory (torrent).
    pub fn enqueue(&self, mut request: Request, schedule: Schedule) -> Result<Id> {
        let (protocol, path) = match &mut request {
            #[cfg(feature = "http")]
            Request::Http(r) => ("http", &mut r.output),
            #[cfg(feature = "torrent")]
            Request::Torrent {
                source,
                output,
                options,
            } => {
                options
                    .validate_seed_limits()
                    .map_err(|_| Error::InvalidInput)?;
                let lower = source.to_ascii_lowercase();
                if !source.starts_with(torrent::source::PRIVATE_PREFIX)
                    && !lower.starts_with("magnet:")
                    && !lower.starts_with("https://")
                    && !(source.len() == 40 && source.bytes().all(|c| c.is_ascii_hexdigit()))
                {
                    *source = Path::new(source)
                        .canonicalize()?
                        .to_str()
                        .ok_or(Error::InvalidInput)?
                        .to_owned();
                }
                (torrent_protocol(options), output)
            }
        };
        let name = path.file_name().ok_or(Error::InvalidInput)?.to_owned();
        let parent = std::path::absolute(&*path)?;
        let parent = parent.parent().ok_or(Error::InvalidInput)?;
        let mut db = self.db.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // Resolve the existing prefix first. Creating a missing parent could
        // itself occupy a queued download's destination.
        let mut existing = parent;
        while !existing.try_exists()? {
            existing = existing.parent().ok_or(Error::InvalidInput)?;
        }
        let suffix = parent
            .strip_prefix(existing)
            .map_err(|_| Error::InvalidInput)?;
        if suffix
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(Error::InvalidInput);
        }
        let parent = existing.canonicalize()?.join(suffix);
        *path = parent.join(name);
        #[cfg(any(windows, target_os = "macos", target_os = "ios"))]
        {
            let key = reservation_key(path)?;
            let state = reservation_key(&self.dir)?;
            if key.starts_with(&state) || state.starts_with(&key) {
                return Err(Error::InvalidInput);
            }
            let mut stmt = tx.prepare("SELECT output FROM jobs")?;
            for other in stmt.query_map([], |row| row.get::<_, String>(0))? {
                let other = reservation_key(Path::new(&other?))?;
                if key.starts_with(&other) || other.starts_with(&key) {
                    return Err(Error::Conflict);
                }
            }
        }
        if path.starts_with(&*self.dir) || self.dir.starts_with(&*path) || path.is_symlink() {
            return Err(Error::InvalidInput);
        }
        if protocol == "http" && path.is_dir() {
            return Err(Error::Conflict);
        }
        {
            let mut query = tx.prepare_cached("SELECT 1 FROM jobs WHERE output=?1")?;
            for ancestor in path.ancestors() {
                if query.exists([ancestor.to_str().ok_or(Error::InvalidInput)?])? {
                    return Err(Error::Conflict);
                }
            }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "ios")))]
        if matches!(protocol, "torrent" | "torrent_limited") {
            let mut rows = tx.prepare("SELECT output FROM jobs")?;
            for other in rows.query_map([], |r| r.get::<_, String>(0))? {
                if Path::new(&other?).starts_with(&*path) {
                    return Err(Error::Conflict);
                }
            }
        }
        fs::create_dir_all(&parent)?;
        if parent.canonicalize()? != parent {
            return Err(Error::Conflict);
        }
        let output = path.to_str().ok_or(Error::InvalidInput)?.to_owned();
        let data = serde_json::to_string(&request)?;
        let changes = tx.execute(
            "INSERT INTO jobs(protocol,output,request,priority,not_before,checksum)
            VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(output) DO NOTHING",
            params![
                protocol,
                output,
                data,
                schedule.priority,
                schedule.not_before,
                Sha256::digest(data.as_bytes()).to_vec()
            ],
        )?;
        if changes == 0 {
            return Err(Error::Conflict);
        }
        let id = tx.last_insert_rowid();
        tx.commit()?;
        drop(db);
        self.emit(id);
        Ok(id)
    }
    pub fn status(&self, id: Id) -> Result<Job> {
        self.db
            .lock()
            .query_row(
                &format!("SELECT {COLUMNS} FROM jobs WHERE id=?1"),
                [id],
                job,
            )
            .optional()?
            .ok_or(Error::Missing)
    }
    pub fn list(&self) -> Result<Vec<Job>> {
        let db = self.db.lock();
        let mut q = db.prepare(&format!(
            "SELECT {COLUMNS} FROM jobs ORDER BY priority DESC,id"
        ))?;
        Ok(q.query_map([], job)?.collect::<rusqlite::Result<_>>()?)
    }
    pub fn stats(&self) -> Result<Stats> {
        let rows = self.list()?;
        Ok(Stats {
            jobs: rows.len(),
            active: rows.iter().filter(|r| r.active).count(),
            complete: rows.iter().filter(|r| r.state == State::Complete).count(),
            failed: rows.iter().filter(|r| r.state == State::Failed).count(),
            downloaded: rows.iter().fold(0, |n, r| n.saturating_add(r.downloaded)),
            uploaded: rows.iter().fold(0, |n, r| n.saturating_add(r.uploaded)),
        })
    }
    fn changed(&self, id: Id, n: usize) -> Result<()> {
        if n == 0 {
            self.status(id)?;
            return Err(Error::InvalidState);
        }
        self.emit(id);
        Ok(())
    }
    pub fn schedule(&self, id: Id, s: Schedule) -> Result<()> {
        let n=self.db.lock().execute("UPDATE jobs SET priority=?2,not_before=?3 WHERE id=?1 AND state IN ('queued','paused','failed')",params![id,s.priority,s.not_before])?;
        self.changed(id, n)
    }
    pub fn pause(&self, id: Id) -> Result<()> {
        let n = self.db.lock().execute(
            "UPDATE jobs SET state='paused' WHERE id=?1 AND state IN ('queued','running','paused')",
            [id],
        )?;
        self.changed(id, n)
    }
    pub fn resume(&self, id: Id) -> Result<()> {
        let n=self.db.lock().execute("UPDATE jobs SET state='queued',error=NULL WHERE id=?1 AND state IN ('paused','failed','queued')",[id])?;
        self.changed(id, n)
    }
    /// Terminal stop. Payload files are never deleted as a side effect.
    pub fn cancel(&self, id: Id) -> Result<()> {
        let n = self.db.lock().execute(
            "UPDATE jobs SET state='cancelled',error=NULL WHERE id=?1 AND state!='complete'",
            [id],
        )?;
        self.changed(id, n)?;
        self.cleanup(id)
    }
    /// Forget an inactive job. Never unlink published files.
    pub fn remove(&self, id: Id) -> Result<()> {
        let mut db = self.db.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let active: bool = tx
            .query_row("SELECT active FROM jobs WHERE id=?1", [id], |r| r.get(0))
            .optional()?
            .ok_or(Error::Missing)?;
        if active {
            return Err(Error::InvalidState);
        }
        self.discard(&tx, id)?;
        tx.execute("DELETE FROM jobs WHERE id=?1", [id])?;
        tx.commit()?;
        let _ = self.events.send(Event::Removed(id));
        Ok(())
    }
    // Keep the reservation until cleanup finishes, even when another process
    // issues remove and immediately enqueues the same destination.
    fn cleanup(&self, id: Id) -> Result<()> {
        let mut db = self.db.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx
            .prepare(
                "SELECT 1 FROM jobs WHERE id=?1 AND active=0 AND state IN ('complete','cancelled')",
            )?
            .exists([id])?
        {
            self.discard(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }
    fn discard(&self, db: &Connection, id: Id) -> Result<()> {
        let protocol: String =
            db.query_row("SELECT protocol FROM jobs WHERE id=?1", [id], |row| {
                row.get(0)
            })?;
        if protocol == "http" && self.dir.join(format!("http-{id}")).exists() {
            #[cfg(feature = "http")]
            match self.read_request(db, id)? {
                Request::Http(r) => {
                    http::discard(&r).map_err(Error::from)?;
                    let _ = fs::remove_dir(self.dir.join(format!("http-{id}")));
                }
                #[cfg(feature = "torrent")]
                _ => return Err(Error::Corrupt),
            }
            #[cfg(not(feature = "http"))]
            return Err(Error::Unsupported);
        }
        Ok(())
    }
    fn request(&self, id: Id) -> Result<Request> {
        self.read_request(&self.db.lock(), id)
    }
    fn read_request(&self, db: &Connection, id: Id) -> Result<Request> {
        let (data, checksum, protocol, output): (String, Vec<u8>, String, String) = db
            .query_row(
                "SELECT request,checksum,protocol,output FROM jobs WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or(Error::Missing)?;
        if Sha256::digest(data.as_bytes())[..] != checksum {
            return Err(Error::Corrupt);
        }
        let request: Request = serde_json::from_str(&data)?;
        let path = Path::new(&output);
        if path.is_symlink()
            || path.parent().ok_or(Error::Corrupt)?.canonicalize()? != path.parent().unwrap()
        {
            return Err(Error::Conflict);
        }
        match request {
            #[cfg(feature = "http")]
            Request::Http(mut r) if protocol == "http" && r.output == path => {
                r.state_dir = Some(self.dir.join(format!("http-{id}")));
                Ok(Request::Http(r))
            }
            #[cfg(feature = "torrent")]
            r @ Request::Torrent { .. }
                if matches!(&r,Request::Torrent{output,options,..}
                    if output==path && protocol == torrent_protocol(options)) =>
            {
                Ok(r)
            }
            _ => Err(Error::Corrupt),
        }
    }
}

#[cfg(feature = "http")]
impl From<http::Error> for Error {
    fn from(error: http::Error) -> Self {
        match error {
            http::Error::Busy => Self::Busy,
            http::Error::Checksum => Self::Integrity,
            http::Error::Invalid => Self::InvalidInput,
            http::Error::Exists => Self::Conflict,
            http::Error::InvalidState => Self::Corrupt,
            http::Error::Storage(e) => Self::Io(e),
            http::Error::Transfer { code, .. } => Self::HttpStatus(code),
            _ => Self::Http,
        }
    }
}

#[cfg(all(test, feature = "http"))]
mod tests {
    use super::*;

    #[test]
    fn unsigned_timestamps_cannot_wrap_into_ready_jobs() {
        let root = tempfile::tempdir().unwrap();
        let e = Engine::open(root.path().join("state")).unwrap();
        let request = Request::Http(http::Request {
            url: "https://example.invalid/file".into(),
            output: root.path().join("file"),
            ..Default::default()
        });
        let mut schedule = Schedule {
            not_before: u64::MAX,
            ..Default::default()
        };
        assert!(e.enqueue(request.clone(), schedule).is_err());
        assert!(e.list().unwrap().is_empty());
        schedule.not_before = i64::MAX as u64;
        let id = e.enqueue(request, schedule).unwrap();
        assert_eq!(e.status(id).unwrap().not_before, schedule.not_before);
    }

    #[test]
    fn full_database_rolls_back_reservation_and_recovers() {
        let root = tempfile::tempdir().unwrap();
        let e = Engine::open(root.path().join("state")).unwrap();
        let request = Request::Http(http::Request {
            url: format!("https://example.invalid/{}", "x".repeat(128 * 1024)),
            output: root.path().join("file"),
            ..Default::default()
        });
        let pages: i64 =
            e.db.lock()
                .query_row("PRAGMA page_count", [], |r| r.get(0))
                .unwrap();
        e.db.lock()
            .pragma_update_and_check(None, "max_page_count", pages, |r| r.get::<_, i64>(0))
            .unwrap();
        let err = e.enqueue(request.clone(), Schedule::default()).unwrap_err();
        assert!(
            matches!(err,Error::Database(rusqlite::Error::SqliteFailure(e,_))
            if e.code==rusqlite::ErrorCode::DiskFull)
        );
        assert!(e.list().unwrap().is_empty());
        e.db.lock()
            .pragma_update_and_check(None, "max_page_count", pages + 512, |r| r.get::<_, i64>(0))
            .unwrap();
        e.enqueue(request, Schedule::default()).unwrap();
        assert_eq!(e.stats().unwrap().jobs, 1);
    }
}
