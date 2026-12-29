//! Native terminal adapter. Search credentials and unresolved choices stay in
//! memory. Only an explicitly confirmed transfer enters the private queue.
use mgl_engine::{
    CancellationToken, Config, ConfigPatch, Engine, Error, Id, Job, Request, Schedule, State, http,
    search::{self, Category, Download, Hit, Indexer, Query, Search, Sort},
    torrent::{
        self,
        source::{self, Discovery, Source},
    },
};
use regex::Regex;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::task::JoinHandle;
use url::Url;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone)]
pub(super) struct Provider {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) categories: Vec<Category>,
    pub(super) enabled_by_default: bool,
    pub(super) can_page: bool,
    pub(super) warning: Option<&'static str>,
}

#[derive(Clone)]
pub(super) struct Spec {
    pub(super) text: String,
    pub(super) indexers: Vec<String>,
    pub(super) category: Category,
    pub(super) sort: Sort,
    pub(super) page: usize,
    pub(super) after: Option<u64>,
    pub(super) include_dead: bool,
    pub(super) timeout: u64,
    pub(super) limit: usize,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            text: String::new(),
            indexers: Vec::new(),
            category: Category::All,
            sort: Sort::Best,
            page: 1,
            after: None,
            include_dead: false,
            timeout: 8,
            limit: 50,
        }
    }
}

#[derive(Clone)]
pub(super) struct Transfer {
    pub(super) filename: String,
    pub(super) private: bool,
    pub(super) seed: bool,
    pub(super) segments: u32,
    pub(super) sha256: Option<String>,
}

impl Default for Transfer {
    fn default() -> Self {
        Self {
            filename: String::new(),
            seed: false,
            private: false,
            segments: 4,
            sha256: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Pause,
    Resume,
    Verify,
    Cancel,
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Http,
    Torrent,
    Local,
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub(super) jobs: Vec<Job>,
    pub(super) config: Config,
    pub(super) worker: &'static str,
}

// Never pass through an inner I/O or network error containing a path or URL.
fn message(error: Error) -> String {
    match error {
        Error::Busy => "Another worker owns the queue.",
        Error::Missing => "The job is no longer available.",
        Error::InvalidState => "This action is unavailable in the current state.",
        Error::Conflict => "This destination is already reserved.",
        Error::InvalidInput => "Check the settings, source and destination.",
        Error::Integrity => "File verification failed.",
        Error::Unsupported => "Unsupported queue version or protocol.",
        Error::Io(_) => "Check directory permissions and available space.",
        Error::Database(_) => "Could not access the queue database.",
        _ => "The engine could not complete this action.",
    }
    .into()
}

static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{C}").unwrap());
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:[a-z][a-z0-9+.-]*://|magnet:|www\.)\S*").unwrap());
static PATH_OR_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:\b(?:https?|magnet|file|mgl-private)\s*[:/?\\]|://|\bwww\.|\burn:btih:|",
        r"\b[a-z0-9.-]+\.[a-z]{2,}[/?#:]|[0-9a-f]{40}|",
        r"\.torrent\b|\\|^/|/\S|\S/|\b[a-z]:\S)",
    ))
    .unwrap()
});

pub(super) fn visible(text: &str) -> String {
    let clean = CONTROL.replace_all(text, "");
    LINK.replace_all(&clean, "[link]")
        .chars()
        .take(512)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// Refuse accidental pastes before contacting any indexer. Include quoted,
// embedded and percent-encoded paths, not just well-formed download sources.
pub(super) fn resembles_link(text: &str) -> bool {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new("%([a-fA-F0-9]{2})").unwrap());
    let decode = |s: &str| {
        ESCAPE
            .replace_all(s, |c: &regex::Captures<'_>| {
                char::from(u8::from_str_radix(&c[1], 16).unwrap()).to_string()
            })
            .into_owned()
    };
    PATH_OR_LINK.is_match(decode(&decode(text)).trim())
}

fn local_path(text: &str) -> Option<PathBuf> {
    let value = match text.chars().next()? {
        q @ ('\'' | '"') => text.strip_prefix(q)?.strip_suffix(q)?.to_owned(),
        _ if cfg!(unix) => text.replace("\\ ", " "),
        _ => text.to_owned(),
    };
    if value.starts_with("//") || value.starts_with(r"\\") || value.contains("://") {
        return None;
    }
    if value.contains(':')
        && !(cfg!(windows)
            && value.as_bytes()[0].is_ascii_alphabetic()
            && value.as_bytes().get(1) == Some(&b':')
            && value[2..].starts_with(['/', '\\'])
            && !value[2..].contains(':'))
    {
        return None;
    }
    let path = if let Some(relative) = value.strip_prefix("~/") {
        env::home_dir()?.join(relative.trim_start_matches('/'))
    } else {
        PathBuf::from(value)
    };
    path.extension()?
        .eq_ignore_ascii_case("torrent")
        .then_some(path)
}

fn magnet(text: &str) -> Option<source::MagnetInfo> {
    if text.contains('#') || text.chars().any(char::is_whitespace) {
        return None;
    }
    if text.contains(':') {
        if !text.get(..8)?.eq_ignore_ascii_case("magnet:?") {
            return None;
        }
        // The SDK accepts the first hash. A confirmation must be unambiguous.
        let mut hashes = url::form_urlencoded::parse(&text.as_bytes()[8..])
            .filter(|(k, _)| {
                k.eq_ignore_ascii_case("xt") || k.to_ascii_lowercase().starts_with("xt.")
            })
            .filter(|(_, v)| v.to_ascii_lowercase().starts_with("urn:btih:"));
        hashes.next()?;
        if hashes.next().is_some() {
            return None;
        }
    }
    let Source::Magnet(m) = source::parse_source(text).ok()? else {
        return None;
    };
    (!m.info_hash.bytes().all(|c| c == b'0')).then_some(m)
}

fn http_url(text: &str) -> Option<Url> {
    let (scheme, tail) = text.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
        || tail.starts_with('/')
        || text.contains('\\')
        || text.chars().any(char::is_whitespace)
        || CONTROL.is_match(text)
    {
        return None;
    }
    let url = Url::parse(text).ok()?;
    (url.has_host() && url.username().is_empty() && url.password().is_none()).then_some(url)
}

pub(super) fn kind(text: &str) -> Option<Kind> {
    if text.len() > 8192 || CONTROL.is_match(text) {
        return None;
    }
    let text = text.trim();
    if http_url(text).is_some() {
        Some(Kind::Http)
    } else if local_path(text).is_some() {
        Some(Kind::Local)
    } else {
        magnet(text).map(|_| Kind::Torrent)
    }
}

const RESERVED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

fn valid_name(name: &str) -> bool {
    static DEVICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³]|conin\$|conout\$) *(?:\.|$)")
            .unwrap()
    });
    !name.is_empty()
        && name.len() <= 200
        && name.trim() == name
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains(RESERVED)
        && !CONTROL.is_match(name)
        && !DEVICE.is_match(name)
}

fn suggest(raw: &str, suffix: &str) -> String {
    let name = visible(raw).replace(RESERVED, "_");
    let name = name.trim_matches([' ', '.']);
    let name = if !suffix.is_empty() && name.to_ascii_lowercase().ends_with(suffix) {
        &name[..name.len() - suffix.len()]
    } else {
        name
    };
    let stem = name[..name.floor_char_boundary(name.len().min(180))].trim_end_matches([' ', '.']);
    format!(
        "{}{suffix}",
        if valid_name(stem) { stem } else { "download" }
    )
}

pub(super) fn suggested(text: &str) -> String {
    let text = text.trim();
    let name = match kind(text) {
        Some(Kind::Local) => {
            local_path(text).and_then(|p| p.file_stem()?.to_str().map(String::from))
        }
        Some(Kind::Torrent) => magnet(text).and_then(|m| m.name),
        Some(Kind::Http) => {
            http_url(text).and_then(|url| url.path_segments()?.next_back().map(String::from))
        }
        None => None,
    };
    suggest(name.as_deref().unwrap_or("download"), "")
}

#[derive(Default)]
enum Worker {
    #[default]
    Idle,
    Failed,
    Running {
        stop: CancellationToken,
        task: JoinHandle<mgl_engine::Result<()>>,
    },
}

pub(super) struct Backend {
    pub(super) downloads: PathBuf,
    pub(super) indexers: Vec<Provider>,
    root: fs::Metadata,
    engine: Engine,
    search: Search,
    configured: BTreeMap<String, Indexer>,
    secrets: Vec<String>,
    external: bool,
    closed: CancellationToken,
    // Serialize job mutations while leaving snapshots usable during verification.
    mutations: tokio::sync::Mutex<()>,
    worker: Mutex<Worker>,
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.closed.cancel();
    }
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (a.dev(), a.ino()) == (b.dev(), b.ino())
    }
    #[cfg(not(unix))]
    {
        // Stable std does not expose Windows file IDs. Recheck canonical
        // paths and reject symlinks separately on every platform.
        a.created().ok() == b.created().ok()
    }
}

impl Backend {
    pub(super) fn open(state: &Path, downloads: &Path, external: bool) -> Result<Self> {
        let engine = Engine::open(state).map_err(message)?;
        let dirs = "Check the state and download directories.";
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(downloads).map_err(|_| dirs)?;
        let root = downloads.symlink_metadata().map_err(|_| dirs)?;
        let downloads = downloads.canonicalize().map_err(|_| dirs)?;
        if !root.is_dir() || downloads.starts_with(state.canonicalize().map_err(|_| dirs)?) {
            return Err("Choose a real download directory outside the queue state.".into());
        }
        let mut indexers: Vec<_> = search::PROVIDERS
            .iter()
            .filter(|p| !p.adult)
            .map(|p| Provider {
                id: p.id.into(),
                name: p.name.into(),
                categories: p
                    .categories
                    .iter()
                    .copied()
                    .filter(|c| *c != Category::Adult)
                    .collect(),
                enabled_by_default: p.enabled_by_default,
                can_page: p.can_page,
                warning: p.warning,
            })
            .collect();
        let mut configured = BTreeMap::new();
        let mut secrets = vec![];
        for (name, base) in env::vars_os() {
            let Some(id) = name
                .to_str()
                .and_then(|v| v.strip_prefix("MGL_TORZNAB_"))
                .and_then(|v| v.strip_suffix("_URL"))
            else {
                continue;
            };
            if !id
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            {
                continue;
            }
            let Some(base) = base.to_str() else {
                continue;
            };
            let key = env::var(format!("MGL_TORZNAB_{id}_KEY")).unwrap_or_default();
            if let Ok(indexer) = Indexer::torznab(&id.to_ascii_lowercase(), base, &key) {
                secrets.push(base.to_owned());
                if !key.is_empty() {
                    secrets.push(key);
                }
                configured.insert(indexer.id().to_owned(), indexer);
            }
        }
        for id in configured.keys() {
            use Category::*;
            indexers.push(Provider {
                id: id.clone(),
                name: id.clone(),
                categories: vec![Movies, Tv, Anime, Music, Apps, Games, Books, Other],
                enabled_by_default: false,
                can_page: true,
                warning: None,
            });
        }
        Ok(Self {
            downloads,
            indexers,
            root,
            engine,
            search: Search::new().map_err(|_| "Unable to initialize indexer transport.")?,
            configured,
            secrets,
            external,
            closed: CancellationToken::new(),
            mutations: tokio::sync::Mutex::new(()),
            worker: Mutex::new(Worker::Idle),
        })
    }

    fn check(&self) -> Result<()> {
        if self.closed.is_cancelled() {
            return Err("The interface has closed.".into());
        }
        Ok(())
    }

    fn online(&self) -> Result<()> {
        self.check()?;
        if self.engine.config().map_err(message)?.offline {
            return Err("Search is disabled while offline.".into());
        }
        Ok(())
    }

    pub(super) fn title(&self, hit: &Hit) -> String {
        let title = visible(&hit.name);
        if self
            .secrets
            .iter()
            .any(|s| hit.name.contains(s) || title.contains(s))
        {
            "[redacted]".into()
        } else {
            title
        }
    }

    pub(super) fn filename(&self, hit: &Hit) -> String {
        let suffix = match hit.provider.as_str() {
            "gutenberg" => ".epub",
            "librivox" => ".zip",
            _ => "",
        };
        suggest(&self.title(hit), suffix)
    }

    pub(super) async fn search(
        &self,
        spec: Spec,
        progress: impl Fn(&search::Status) + Send + Sync,
    ) -> Result<Arc<search::Response>> {
        self.online()?;
        if spec.text.trim().is_empty()
            || spec.text.len() > 1024
            || CONTROL.is_match(&spec.text)
            || resembles_link(&spec.text)
        {
            return Err("Enter a title. Add links and local files separately.".into());
        }
        // Never silently revert to public defaults after the user clears
        // the active sources, or accept a mirror pasted as an indexer ID.
        if spec.indexers.is_empty() || spec.category == Category::Adult {
            return Err("Choose at least one eligible indexer.".into());
        }
        let mut indexes = Vec::new();
        for id in &spec.indexers {
            if !self.indexers.iter().any(|p| p.id == *id) {
                return Err("Choose a listed indexer.".into());
            }
            indexes.push(match self.configured.get(id) {
                Some(indexer) => indexer.clone(),
                None => Indexer::builtin(id).map_err(|_| "Unknown indexer.")?,
            });
        }
        let mut query = Query::new(spec.text, indexes);
        query.category = spec.category;
        query.sort = spec.sort;
        query.page = spec.page;
        query.after = spec.after;
        query.hide_dead = !spec.include_dead;
        query.timeout = Duration::from_secs(spec.timeout);
        query.limit = spec.limit;
        self.search
            .search_with_progress(&query, progress)
            .await
            .map(Arc::new)
            .map_err(|_| "Check the search settings and selected indexer categories.".into())
    }

    fn destination(&self, name: &str) -> Result<PathBuf> {
        if !valid_name(name) {
            return Err("Use one file or folder name without paths or reserved characters.".into());
        }
        if !self
            .downloads
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && same_file(&m, &self.root))
            || !self
                .downloads
                .canonicalize()
                .is_ok_and(|p| p == self.downloads)
        {
            return Err("The download directory changed. Restart the interface.".into());
        }
        let output = self.downloads.join(name);
        match output.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(output),
            _ => Err("That name is unavailable. Choose another.".into()),
        }
    }

    fn local_source(&self, text: &str) -> Result<String> {
        let bad = "Choose a regular local .torrent file of at most 10 MiB.";
        let path = local_path(text).ok_or(bad)?;
        let meta = path.symlink_metadata().map_err(|_| bad)?;
        if !meta.is_file() || !(1..=10 * 1024 * 1024).contains(&meta.len()) {
            return Err(bad.into());
        }
        let path = path.canonicalize().map_err(|_| bad)?;
        if !same_file(&meta, &path.symlink_metadata().map_err(|_| bad)?) {
            return Err(bad.into());
        }
        Ok(path.to_str().ok_or(bad)?.to_owned())
    }

    pub(super) async fn add(&self, source: String, options: Transfer) -> Result<Id> {
        self.check()?;
        let download = match kind(&source) {
            Some(Kind::Http) => Download::Direct(source.trim().into()),
            Some(Kind::Torrent) => Download::Magnet(source.trim().into()),
            Some(Kind::Local) => {
                let source = self.local_source(source.trim())?;
                return self.enqueue(source, false, options).await;
            }
            None => return Err("Enter an HTTP URL, magnet, v1 hash or local .torrent file.".into()),
        };
        self.download(download, options).await
    }

    pub(super) async fn select(
        &self,
        reply: Arc<search::Response>,
        selection: String,
        mut options: Transfer,
    ) -> Result<Id> {
        self.online()?;
        let hit = reply
            .results()
            .iter()
            .find(|r| r.selection == selection && r.available)
            .ok_or("The selected result is unavailable.")?;
        self.destination(&options.filename)?;
        // Resolve exactly the displayed, merged response. A late duplicate
        // may require private discovery even when the original hit was public.
        options.private |= hit.policy == search::Policy::Private;
        let download = reply
            .resolve(&hit.id)
            .await
            .map_err(|_| "Could not resolve the selected result.")?;
        self.download(download, options).await
    }

    async fn download(&self, download: Download, mut options: Transfer) -> Result<Id> {
        let (source, http) = match download {
            Download::Direct(url) => (url, true),
            Download::Magnet(uri) => {
                let m = magnet(&uri).ok_or("Invalid magnet or info hash.")?;
                options.private |= m.discovery == Discovery::Private;
                if options.private && m.trackers.is_empty() {
                    return Err("Private discovery requires a tracker.".into());
                }
                (uri, false)
            }
            Download::PrivateFile(bytes) => {
                options.private = true;
                (
                    source::private_file(&bytes)
                        .map_err(|_| "Invalid private torrent metadata.")?,
                    false,
                )
            }
        };
        self.enqueue(source, http, options).await
    }

    async fn enqueue(&self, source: String, http: bool, options: Transfer) -> Result<Id> {
        let _guard = self.mutations.lock().await;
        self.check()?;
        let output = self.destination(&options.filename)?;
        let request = if http {
            if options.private || options.seed || http_url(&source).is_none() {
                return Err("Check the HTTP URL and disable torrent options.".into());
            }
            if !(1..=32).contains(&options.segments)
                || options
                    .sha256
                    .as_ref()
                    .is_some_and(|h| h.len() != 64 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                return Err(
                    "Use 1–32 segments and a blank or 64-digit hexadecimal SHA-256.".into(),
                );
            }
            Request::Http(http::Request {
                url: source,
                output,
                segments: options.segments,
                sha256: options.sha256,
                ..Default::default()
            })
        } else {
            if options.sha256.is_some() {
                return Err("SHA-256 is only available for HTTP downloads.".into());
            }
            Request::Torrent {
                source,
                output,
                options: torrent::Options {
                    private: options.private,
                    seed: options.seed,
                    ..Default::default()
                },
            }
        };
        let id = self
            .engine
            .enqueue(request, Schedule::default())
            .map_err(message)?;
        // Enqueue already committed. A worker ownership conflict belongs
        // in the snapshot, never in the list of transfers to retry.
        let _ = self.start_locked().await;
        Ok(id)
    }

    fn status(&self) -> &'static str {
        if self.external {
            return "external";
        }
        match &*self.worker.lock().unwrap() {
            Worker::Running { task, .. } if !task.is_finished() => "running",
            Worker::Idle => "idle",
            _ => "failed",
        }
    }

    pub(super) fn snapshot(&self) -> Result<Snapshot> {
        self.check()?;
        let mut jobs = self.engine.list().map_err(message)?;
        for job in &mut jobs {
            let name = job.output.file_name().unwrap_or_default().to_string_lossy();
            job.output = PathBuf::from(visible(&name));
        }
        Ok(Snapshot {
            jobs,
            config: self.engine.config().map_err(message)?,
            worker: self.status(),
        })
    }

    pub(super) fn configure(&self, patch: ConfigPatch) -> Result<Config> {
        self.check()?;
        self.engine.update_config(patch).map_err(message)
    }

    pub(super) async fn start(&self) -> Result<()> {
        let _guard = self.mutations.lock().await;
        self.start_locked().await
    }

    async fn start_locked(&self) -> Result<()> {
        self.check()?;
        if self.external || self.status() == "running" {
            return Ok(());
        }
        let engine = self.engine.clone();
        let stop = self.closed.child_token();
        let token = stop.clone();
        let mut run = Box::pin(async move { engine.run(token, true).await });
        // Engine::run acquires exclusive ownership before its first await.
        // Poll once so a busy queue is reported before announcing success.
        tokio::select! {
            biased;
            result = &mut run => {
                *self.worker.lock().unwrap() = Worker::Failed;
                return result.map_err(message);
            }
            _ = std::future::ready(()) => {}
        }
        *self.worker.lock().unwrap() = Worker::Running {
            stop,
            task: tokio::spawn(run),
        };
        Ok(())
    }

    async fn stop_locked(&self) {
        let worker = std::mem::take(&mut *self.worker.lock().unwrap());
        if let Worker::Running { stop, task } = worker {
            stop.cancel();
            let _ = task.await;
        }
    }

    pub(super) async fn close(&self) {
        self.closed.cancel();
        let _guard = self.mutations.lock().await;
        self.stop_locked().await;
    }

    pub(super) async fn action(&self, action: Action, id: Id) -> Result<()> {
        let _guard = self.mutations.lock().await;
        self.check()?;
        match action {
            Action::Pause => self.engine.pause(id),
            Action::Resume => {
                self.engine.resume(id).map_err(message)?;
                return self.start_locked().await.map_err(|reason| {
                    format!("Job #{id} was queued. The local worker did not start. {reason}")
                });
            }
            Action::Cancel => self.engine.cancel(id),
            Action::Remove => self.engine.remove(id),
            Action::Verify => {
                // Verification also requires exclusive ownership. Only pause
                // our own idle worker and restore it after any verify outcome.
                let restart = self.status() == "running";
                if restart {
                    // Invalid requests must not release a healthy worker's lock.
                    // Engine::verify rechecks the state after taking ownership.
                    if self.engine.status(id).map_err(message)?.state != State::Complete {
                        return Err(message(Error::InvalidState));
                    }
                    if self
                        .engine
                        .list()
                        .map_err(message)?
                        .iter()
                        .any(|j| j.active || j.state == State::Queued)
                    {
                        return Err("Wait for pending transfers to finish before verifying.".into());
                    }
                    self.stop_locked().await;
                }
                let outcome = self.engine.verify(id).await;
                if restart && !self.closed.is_cancelled() {
                    self.start_locked().await?;
                }
                outcome
            }
        }
        .map_err(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "1234567890abcdeffedcba098765432112345678";

    fn open(dir: &Path, external: bool) -> Backend {
        Backend::open(&dir.join("state"), &dir.join("downloads"), external).unwrap()
    }

    fn transfer(name: &str) -> Transfer {
        Transfer {
            filename: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn sources_do_not_become_queries_or_leak_into_names() {
        for title in ["ubuntu.iso", "literature 2", "song.mp3"] {
            assert!(!resembles_link(title));
        }
        for raw in [
            HASH,
            r"C:\Users\person\secret",
            "file.torrent",
            "'My ISO.torrent'",
            "draft /Users/private/item",
            "~/Downloads/",
            "../item",
            "example.com?passkey=1",
            "bad magnet:?xt=abc",
            "mgl-private:metadata",
            "https%253A%252F%252Ftest.invalid",
            "file%252Etorrent",
        ] {
            assert!(resembles_link(raw), "{raw}");
        }
        for source in [
            "file:///tmp/local.torrent",
            "//server/file.torrent",
            "https://user:pass@host",
            "http:///host",
            "http://host/\n",
            "magnet:?dn=missing",
            &"0".repeat(40),
            &format!("magnet:?xt=urn:btih:{HASH}&xt=urn:btih:{HASH}"),
        ] {
            assert_eq!(kind(source), None);
        }
        assert_eq!(kind(HASH), Some(Kind::Torrent));
        assert_eq!(kind("'sample file.torrent'"), Some(Kind::Local));
        assert_eq!(suggested("'sample file.torrent'"), "sample file");
        assert_eq!(
            suggested(&format!("magnet:?xt=urn:btih:{HASH}&dn=Test&tr=private")),
            "Test"
        );
        assert_eq!(
            suggested("https://example.org/item.bin?key=private"),
            "item.bin"
        );
        assert_eq!(
            visible("Name\u{202e} https://test.invalid/?passkey=1\x1b"),
            "Name [link]"
        );
        for bad in [
            "",
            "..",
            ".secret",
            "../other",
            "drive:file",
            r"a\b",
            "CON",
            "COM2.txt",
            "name\u{202e}",
            "trailing ",
            "name.",
            &"é".repeat(110),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(valid_name(&suggest(&"歌".repeat(200), ".epub")));
    }

    #[tokio::test]
    async fn external_queue_validates_each_source_and_destination() {
        let dir = tempfile::tempdir().unwrap();
        let backend = open(dir.path(), true);
        assert_eq!(backend.snapshot().unwrap().worker, "external");
        let source = dir.path().join("My File.torrent");
        fs::write(
            &source,
            b"d4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:12345678901234567890ee",
        )
        .unwrap();
        let raw = format!("'{}'", source.display());
        backend
            .add(
                raw,
                Transfer {
                    private: true,
                    seed: true,
                    ..transfer("local")
                },
            )
            .await
            .unwrap();
        let url = "http://127.0.0.1/fixture?token=test";
        for bad in [
            Transfer {
                segments: 33,
                ..transfer("file")
            },
            Transfer {
                sha256: Some("not-a-digest".into()),
                ..transfer("file")
            },
            transfer("../file"),
            transfer("local"),
        ] {
            assert!(backend.add(url.into(), bad).await.is_err());
        }
        backend
            .add(
                url.into(),
                Transfer {
                    segments: 3,
                    sha256: Some("a".repeat(64)),
                    ..transfer("file")
                },
            )
            .await
            .unwrap();
        let id = backend.add(HASH.into(), transfer("other")).await.unwrap();
        for (action, state) in [
            (Action::Pause, State::Paused),
            (Action::Resume, State::Queued),
            (Action::Cancel, State::Cancelled),
        ] {
            backend.action(action, id).await.unwrap();
            assert_eq!(backend.engine.status(id).unwrap().state, state);
        }
        backend.action(Action::Remove, id).await.unwrap();
        let snapshot = backend.snapshot().unwrap();
        assert_eq!(snapshot.jobs.len(), 2);
        assert!(
            snapshot
                .jobs
                .iter()
                .all(|j| j.state == State::Queued && j.output.is_relative())
        );
        backend.close().await;
        assert!(backend.start().await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_symlinks_and_replaced_root() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let backend = open(dir.path(), true);
        let source = dir.path().join("link.torrent");
        let target = dir.path().join("target");
        fs::write(&target, b"test").unwrap();
        symlink(target, &source).unwrap();
        assert!(
            backend
                .add(source.to_str().unwrap().into(), transfer("target"))
                .await
                .is_err()
        );
        symlink("missing", backend.downloads.join("out")).unwrap();
        assert!(backend.add(HASH.into(), transfer("out")).await.is_err());
        fs::rename(&backend.downloads, dir.path().join("old")).unwrap();
        fs::create_dir(&backend.downloads).unwrap();
        assert!(backend.add(HASH.into(), transfer("out")).await.is_err());
        assert!(backend.snapshot().unwrap().jobs.is_empty());
    }

    #[tokio::test]
    async fn busy_owner_retains_committed_job_and_shutdown_releases_lock() {
        let dir = tempfile::tempdir().unwrap();
        let owner = open(dir.path(), false);
        owner
            .configure(ConfigPatch {
                offline: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(owner.snapshot().unwrap().worker, "idle");
        owner.start().await.unwrap();
        let client = open(dir.path(), false);
        let id = client.add(HASH.into(), transfer("test")).await.unwrap();
        let snapshot = client.snapshot().unwrap();
        assert_eq!(snapshot.worker, "failed");
        assert_eq!(snapshot.jobs[0].id, id);
        assert_eq!(snapshot.jobs[0].state, State::Queued);
        assert!(client.start().await.unwrap_err().contains("Another worker"));
        let error = client.action(Action::Resume, id).await.unwrap_err();
        assert!(error.contains("Job #1 was queued") && error.contains("Another worker"));
        assert_eq!(owner.snapshot().unwrap().jobs.len(), 1);
        owner.close().await;
        client.action(Action::Pause, 1).await.unwrap();
        client.action(Action::Resume, 1).await.unwrap();
        client.action(Action::Pause, 1).await.unwrap();
        let worker_id = || match &*client.worker.lock().unwrap() {
            Worker::Running { task, .. } => task.id(),
            _ => panic!("worker should be running"),
        };
        let before = worker_id();
        assert!(client.action(Action::Verify, 1).await.is_err());
        assert_eq!(before, worker_id());
        assert_eq!(client.snapshot().unwrap().worker, "running");
        client.close().await;
    }

    #[tokio::test]
    async fn private_result_resolves_from_the_exact_in_memory_response() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut backend = open(dir.path(), true);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let indexer = Indexer::torznab("fixture", &base, "scrub-me").unwrap();
        let id = indexer.id().to_owned();
        backend.configured.insert(id.clone(), indexer);
        backend.secrets.push("scrub-me".into());
        backend.indexers.push(Provider {
            id: id.clone(),
            name: id.clone(),
            categories: vec![Category::Books],
            enabled_by_default: false,
            can_page: true,
            warning: None,
        });
        let spec = Spec {
            text: "test".into(),
            indexers: vec![id],
            ..Default::default()
        };
        assert!(
            backend
                .search(
                    Spec {
                        text: "private.torrent".into(),
                        ..spec.clone()
                    },
                    |_| {}
                )
                .await
                .is_err()
        );
        assert!(
            backend
                .search(
                    Spec {
                        indexers: vec![],
                        ..spec.clone()
                    },
                    |_| {}
                )
                .await
                .is_err()
        );
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = BufReader::new(&conn).lines();
            let line = request.next().unwrap().unwrap();
            assert!(line.contains("q=test") && line.contains("apikey=scrub-me"));
            for header in request {
                if header.unwrap().is_empty() {
                    break;
                }
            }
            let body = format!(
                r#"<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>
                <item><title>Sample scrub-me</title>
                <torznab:attr name="private" value="1"/>
                <torznab:attr name="seeders" value="7"/>
                <link>magnet:?xt=urn:btih:{HASH}&amp;tr=https%3A%2F%2Ftracker.example%2Fa</link>
                </item></channel></rss>"#
            );
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/rss+xml\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let progress = Mutex::new(Vec::new());
        let reply = backend
            .search(spec, |s| progress.lock().unwrap().push(s.count))
            .await
            .unwrap();
        assert_eq!(reply.sources()[0].error, None);
        assert_eq!(progress.into_inner().unwrap(), vec![1]);
        server.join().unwrap();
        let hit = &reply.results()[0];
        assert_eq!(hit.policy, search::Policy::Private);
        assert_eq!(backend.title(hit), "[redacted]");
        assert!(!backend.filename(hit).contains("scrub-me"));
        let selection = hit.selection.clone();
        assert!(
            backend
                .select(reply.clone(), "unknown".into(), transfer("out"))
                .await
                .is_err()
        );
        let id = backend
            .select(reply, selection, transfer("out"))
            .await
            .unwrap();
        assert_eq!(backend.engine.status(id).unwrap().protocol, "torrent");
    }
}
