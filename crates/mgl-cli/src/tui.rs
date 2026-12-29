//! Native terminal frontend. A single event loop owns all view state.
mod backend;
mod brand;
mod prefs;
#[cfg(test)]
mod tests;
mod view;

use backend::{Action, Backend, Kind, Snapshot, Spec, Transfer, kind, suggested, visible};
use crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode as Key, KeyEvent,
        KeyEventKind, KeyModifiers,
    },
    execute,
};
use mgl_engine::{
    Id, State,
    search::{Category, Hit, Response, Sort},
};
pub(crate) use prefs::{Changes, preferences};
use prefs::{Prefs, SETTINGS};
use std::{
    collections::{BTreeSet, HashMap},
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

#[derive(clap::Args)]
pub(super) struct Options {
    /// Use a dedicated output directory (default ~/Downloads/Maglev).
    #[arg(long)]
    downloads: Option<PathBuf>,
    /// Queue only. A separate 'maglev run --watch' owns transfers.
    #[arg(long)]
    external_worker: bool,
    /// Keep the train and skyline still for this session.
    #[arg(long)]
    no_motion: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Search,
    Transfers,
    Indexers,
    Media,
    Settings,
}
const TABS: [Tab; 5] = [
    Tab::Search,
    Tab::Transfers,
    Tab::Indexers,
    Tab::Media,
    Tab::Settings,
];
const CATEGORIES: [Category; 9] = [
    Category::All,
    Category::Movies,
    Category::Tv,
    Category::Anime,
    Category::Music,
    Category::Apps,
    Category::Games,
    Category::Books,
    Category::Other,
];
const SORTS: [Sort; 5] = [
    Sort::Best,
    Sort::Seeders,
    Sort::Newest,
    Sort::Size,
    Sort::Name,
];
const PICKS: [&str; 7] = [
    "Ubuntu Desktop",
    "Debian Linux",
    "Fedora Workstation",
    "Big Buck Bunny",
    "Sintel",
    "Alice in Wonderland",
    "The Adventures of Sherlock Holmes",
];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    List,
    Query,
    Source,
    Filename,
    Digest,
    MediaUrl,
    Mime,
    Number(usize),
    Help,
    Suggestions,
    Sort,
    Category,
    Confirm(Action, Id),
    Batch,
}
impl Mode {
    fn editing(self) -> bool {
        matches!(
            self,
            Self::Query
                | Self::Source
                | Self::Filename
                | Self::Digest
                | Self::MediaUrl
                | Self::Mime
                | Self::Number(_)
        )
    }
}
#[derive(Default)]
struct Editor {
    value: String,
    at: usize,
}
impl Editor {
    fn insert(&mut self, text: &str) -> Result<(), String> {
        if self.value.len() + text.len() > 8192 || text.chars().any(char::is_control) {
            return Err("Use one line up to 8192 bytes.".into());
        }
        self.value.insert_str(self.at, text);
        self.at += text.len();
        Ok(())
    }
    fn key(&mut self, k: Key) -> Result<(), String> {
        let prev = self.value[..self.at]
            .char_indices()
            .next_back()
            .map_or(0, |p| p.0);
        let next = self.value[self.at..]
            .chars()
            .next()
            .map_or(self.at, |c| self.at + c.len_utf8());
        match k {
            Key::Left => self.at = prev,
            Key::Right => self.at = next,
            Key::Home => self.at = 0,
            Key::End => self.at = self.value.len(),
            Key::Backspace => {
                self.value.drain(prev..self.at);
                self.at = prev
            }
            Key::Delete => {
                self.value.drain(self.at..next);
            }
            Key::Char(c) => self.insert(&c.to_string())?,
            _ => {}
        }
        Ok(())
    }
}
#[derive(Clone)]
struct Draft {
    source: String,
    selection: Option<String>,
    opts: Transfer,
    label: String,
    http: bool,
}
enum Update {
    Progress(u64, String),
    Found(u64, Result<Arc<Response>, String>),
    Added(Option<String>, Result<Id, String>),
    Done(Result<String, String>),
}
struct App {
    backend: Arc<Backend>,
    state: PathBuf,
    prefs: Prefs,
    snapshot: Snapshot,
    tx: UnboundedSender<Update>,
    rx: UnboundedReceiver<Update>,
    tab: Tab,
    mode: Mode,
    previous: Mode,
    help: usize,
    at: [usize; 5],
    menu: usize,
    editor: Editor,
    pending_query: Option<Editor>,
    notice: String,
    query: String,
    sort: Sort,
    category: Category,
    page: usize,
    cursors: HashMap<usize, u64>,
    generation: u64,
    search: Option<tokio::task::JoinHandle<()>>,
    progress: Vec<String>,
    reply: Option<Arc<Response>>,
    marks: BTreeSet<usize>,
    added: BTreeSet<String>,
    drafts: Vec<Draft>,
    name: String,
    media: String,
    mime: String,
    busy: bool,
    batch: Option<mgl_engine::CancellationToken>,
    failures: Vec<String>,
    count: usize,
    samples: HashMap<Id, (Instant, u64)>,
    rates: HashMap<Id, f64>,
    tick: u64,
    still: bool,
    quit: bool,
}
impl App {
    fn open(dir: PathBuf, downloads: PathBuf, external: bool, still: bool) -> Result<Self, String> {
        let backend = Arc::new(Backend::open(&dir, &downloads, external)?);
        let prefs = Prefs::load(&dir).map_err(
            |_| "Invalid terminal preferences. Run maglev preferences --reset to restore defaults.",
        )?;
        let snapshot = backend.snapshot()?;
        let (tx, rx) = unbounded_channel();
        let mut a = Self {
            backend,
            state: dir,
            prefs,
            snapshot,
            tx,
            rx,
            tab: Tab::Search,
            mode: Mode::Query,
            previous: Mode::List,
            help: 0,
            at: [0; 5],
            editor: Editor::default(),
            pending_query: None,
            menu: 0,
            notice: String::new(),
            query: String::new(),
            sort: Sort::Best,
            category: Category::All,
            page: 1,
            cursors: HashMap::new(),
            generation: 0,
            search: None,
            progress: vec![],
            reply: None,
            marks: BTreeSet::new(),
            added: BTreeSet::new(),
            drafts: vec![],
            name: String::new(),
            media: String::new(),
            mime: String::new(),
            busy: false,
            batch: None,
            failures: vec![],
            count: 0,
            samples: HashMap::new(),
            rates: HashMap::new(),
            tick: 0,
            still,
            quit: false,
        };
        a.refresh();
        a.at[1] = 0;
        Ok(a)
    }
    fn refresh(&mut self) {
        let Ok(mut snap) = self.backend.snapshot() else {
            self.notice = "Could not refresh the queue.".into();
            return;
        };
        let id = self.snapshot.jobs.get(self.at[1]).map(|j| j.id);
        snap.jobs.sort_by_key(|j| {
            (
                !(j.active || j.state == State::Queued),
                std::cmp::Reverse(j.id),
            )
        });
        self.at[1] = snap
            .jobs
            .iter()
            .position(|j| Some(j.id) == id)
            .unwrap_or_default();
        let now = Instant::now();
        let mut live = HashMap::new();
        self.rates.clear();
        for j in snap.jobs.iter().filter(|j| j.state == State::Running) {
            if let Some((t, n)) = self.samples.get(&j.id) {
                let elapsed = now.duration_since(*t).as_secs_f64();
                if elapsed > 0.05 && j.downloaded > *n {
                    self.rates
                        .insert(j.id, (j.downloaded - *n) as f64 / elapsed);
                }
            }
            live.insert(j.id, (now, j.downloaded));
        }
        self.samples = live;
        if snap.config.offline && !self.snapshot.config.offline {
            self.invalidate()
        }
        self.snapshot = snap;
    }
    fn edit(&mut self, mode: Mode, value: String) {
        self.mode = mode;
        self.notice.clear();
        self.editor = Editor {
            at: value.len(),
            value,
        };
    }
    fn hits(&self) -> &[Hit] {
        self.reply.as_ref().map_or(&[], |r| r.results())
    }
    fn invalidate(&mut self) {
        if let Some(job) = self.search.take() {
            job.abort();
        }
        self.generation += 1;
        self.reply = None;
        self.progress.clear();
        self.at[0] = 0;
        self.marks.clear();
        self.added.clear();
        self.cursors.clear();
        self.page = 1;
    }
    fn find(&mut self, page: usize) -> Result<(), String> {
        if self.query.is_empty() {
            self.edit(Mode::Query, String::new());
            return Ok(());
        }
        if self.prefs.indexers.is_empty() {
            return Err("Select at least one source in Indexers.".into());
        }
        if self
            .prefs
            .indexers
            .iter()
            .any(|id| !self.backend.indexers.iter().any(|p| p.id == *id))
        {
            return Err("A configured indexer is missing. Check the environment or reset with D in Indexers.".into());
        }
        let mut cursors = std::mem::take(&mut self.cursors);
        cursors.retain(|n, _| *n <= page);
        self.invalidate();
        self.cursors = cursors;
        self.page = page;
        let spec = Spec {
            text: self.query.clone(),
            indexers: self.prefs.indexers.clone(),
            category: self.category,
            sort: self.sort,
            page,
            after: self.cursors.get(&page).copied(),
            timeout: self.prefs.timeout,
            limit: self.prefs.limit,
            include_dead: self.prefs.include_dead,
        };
        self.tab = Tab::Search;
        self.mode = Mode::List;
        let (b, tx, id) = (self.backend.clone(), self.tx.clone(), self.generation);
        self.search = Some(tokio::spawn(async move {
            let r = b
                .search(spec, |s| {
                    let _ = tx.send(Update::Progress(
                        id,
                        format!(
                            "{} {}",
                            s.id,
                            s.error
                                .map(|e| e.to_string())
                                .unwrap_or_else(|| s.count.to_string())
                        ),
                    ));
                })
                .await;
            let _ = tx.send(Update::Found(id, r));
        }));
        Ok(())
    }
    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Update::Progress(id, text) if id == self.generation => self.progress.push(text),
                Update::Found(id, result) if id == self.generation => {
                    self.search = None;
                    match result {
                        Ok(r) => {
                            for s in r.sources() {
                                if let Some(cursor) = s.next_cursor {
                                    self.cursors.insert(self.page + 1, cursor);
                                }
                            }
                            let failed = r.sources().iter().filter(|s| s.error.is_some()).count();
                            if failed > 0 {
                                self.notice =
                                    format!("{failed} indexer(s) failed. See Indexers for details.")
                            }
                            self.reply = Some(r)
                        }
                        Err(msg) => self.notice = msg,
                    }
                }
                Update::Added(token, result) => match result {
                    Ok(_id) => {
                        self.count += 1;
                        if let Some(t) = token {
                            self.added.insert(t);
                        }
                    }
                    Err(msg) => self.failures.push(msg),
                },
                Update::Done(r) => {
                    self.busy = false;
                    self.refresh();
                    if self.batch.take().is_some() {
                        let added = &self.added;
                        let reply = &self.reply;
                        self.marks.retain(|i| {
                            reply
                                .as_ref()
                                .and_then(|r| r.results().get(*i))
                                .is_some_and(|h| !added.contains(&h.selection))
                        });
                        if self.failures.is_empty() && self.count == self.drafts.len() {
                            self.tab = Tab::Transfers;
                            self.mode = Mode::List;
                            self.at[1] = 0;
                            self.drafts.clear();
                            self.editor = Editor::default();
                        } else if self.drafts.len() == 1 {
                            self.mode = Mode::Filename
                        } else {
                            self.mode = Mode::List;
                            self.drafts.clear();
                        }
                        self.notice = format!(
                            "{} added. {}",
                            self.count,
                            self.failures.first().map(String::as_str).unwrap_or(
                                if self.marks.is_empty() {
                                    ""
                                } else {
                                    "Remaining rows stay marked."
                                }
                            )
                        );
                        if self.snapshot.worker == "failed" {
                            self.notice
                                .push_str(" Worker unavailable. Check ownership.")
                        }
                    } else {
                        self.notice = r.unwrap_or_else(|e| e);
                    }
                }
                _ => {}
            }
        }
    }
    fn direct(&mut self, source: String, k: Kind) {
        let http = k == Kind::Http;
        let label = if http
            && source
                .split(['?', '#'])
                .next()
                .is_some_and(|path| path.to_ascii_lowercase().ends_with(".torrent"))
        {
            "HTTP · saves the .torrent file only".into()
        } else if http {
            classify(
                &source,
                if self.tab == Tab::Media && self.mode == Mode::List {
                    &self.mime
                } else {
                    ""
                },
            )
        } else if k == Kind::Local {
            "Local torrent".into()
        } else {
            "BitTorrent".into()
        };
        let opts = Transfer {
            filename: suggested(&source),
            segments: self.prefs.segments,
            private: !http && self.prefs.private,
            seed: !http && self.prefs.seed,
            sha256: None,
        };
        self.edit(Mode::Filename, opts.filename.clone());
        self.drafts = vec![Draft {
            source,
            selection: None,
            opts,
            label,
            http,
        }];
    }
    fn review(&mut self, marked: bool) -> Result<(), String> {
        if self.busy {
            return Err("Wait for the current operation.".into());
        }
        let mut names: BTreeSet<_> = self
            .snapshot
            .jobs
            .iter()
            .map(|j| j.output.to_string_lossy().to_lowercase())
            .collect();
        let indices = if marked && !self.marks.is_empty() {
            self.marks.clone()
        } else {
            BTreeSet::from([self.at[0]])
        };
        let mut drafts = Vec::new();
        for i in indices {
            let hit = self.hits().get(i).ok_or("Select a result.")?;
            if !hit.available || self.added.contains(&hit.selection) {
                return Err("Unavailable or already added.".into());
            }
            let original = self.backend.filename(hit);
            let mut filename = original.clone();
            let mut n = 1;
            while names.contains(&filename.to_lowercase())
                || self.backend.downloads.join(&filename).exists()
            {
                n += 1;
                let (stem, ext) = if hit.direct {
                    original
                        .rsplit_once('.')
                        .map(|(s, e)| (s, format!(".{e}")))
                        .unwrap_or((&original, String::new()))
                } else {
                    (original.as_str(), String::new())
                };
                filename = format!("{stem} ({n}){ext}");
            }
            names.insert(filename.to_lowercase());
            let label = format!(
                "{} · {:?}  {}",
                hit.provider,
                hit.policy,
                hit.warning.unwrap_or("")
            );
            let opts = Transfer {
                filename,
                segments: self.prefs.segments,
                seed: !hit.direct && self.prefs.seed,
                ..Default::default()
            };
            drafts.push(Draft {
                selection: Some(hit.selection.clone()),
                source: String::new(),
                opts,
                label,
                http: hit.direct,
            });
        }
        if drafts.len() == 1 {
            self.edit(Mode::Filename, drafts[0].opts.filename.clone())
        } else {
            self.mode = Mode::Batch;
            self.menu = 0;
        }
        self.drafts = drafts;
        Ok(())
    }
    fn submit(&mut self) -> Result<(), String> {
        if self.busy || self.drafts.is_empty() {
            return Err("Wait for the current operation.".into());
        }
        if self.mode == Mode::Filename {
            self.drafts[0].opts.filename = self.editor.value.trim().to_string();
        }
        let drafts = self.drafts.clone();
        let response = self.reply.clone();
        let tx = self.tx.clone();
        let b = self.backend.clone();
        let stop = mgl_engine::CancellationToken::new();
        self.batch = Some(stop.clone());
        self.busy = true;
        self.failures.clear();
        self.count = 0;
        tokio::spawn(async move {
            for d in drafts {
                if stop.is_cancelled() {
                    break;
                }
                let r = match &d.selection {
                    Some(t) => match &response {
                        Some(r) => b.select(r.clone(), t.clone(), d.opts).await,
                        None => Err("Search again to refresh the results.".into()),
                    },
                    None => b.add(d.source, d.opts).await,
                };
                let _ = tx.send(Update::Added(d.selection, r));
            }
            let _ = tx.send(Update::Done(Ok(String::new())));
        });
        Ok(())
    }
    fn action(&mut self, action: Option<Action>, id: Id) -> Result<(), String> {
        if self.busy {
            return Err("Wait for the current operation.".into());
        }
        self.busy = true;
        self.mode = Mode::List;
        let b = self.backend.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = if let Some(a) = action {
                b.action(a, id)
                    .await
                    .map(|_| format!("{a:?} · job #{id} succeeded"))
            } else {
                b.start().await.map(|_| "Worker started".into())
            };
            let _ = tx.send(Update::Done(result));
        });
        Ok(())
    }

    fn edit_query(&mut self) {
        self.tab = Tab::Search;
        self.edit(Mode::Query, self.query.clone());
        if let Some(editor) = self.pending_query.take() {
            self.editor = editor;
        }
    }

    fn switch(&mut self, tab: Tab) {
        // A tab change is temporary. Never treat a draft as a submitted search.
        if self.mode == Mode::Query
            && tab != Tab::Search
            && (!self.query.is_empty() || !self.editor.value.is_empty())
        {
            self.pending_query = Some(std::mem::take(&mut self.editor));
        }
        self.tab = tab;
        self.mode = Mode::List;
        self.editor = Editor::default();
        self.drafts.clear();
        if tab == Tab::Search && (self.query.is_empty() || self.pending_query.is_some()) {
            self.edit_query()
        }
        if tab == Tab::Media && self.media.is_empty() {
            self.mode = Mode::MediaUrl
        }
    }
    fn accept(&mut self) -> Result<(), String> {
        let text = self.editor.value.trim().to_owned();
        match self.mode {
            Mode::Query | Mode::Source => {
                if text.is_empty() && self.mode == Mode::Query {
                    self.mode = Mode::Suggestions;
                    self.menu = 0;
                } else if let Some(kind) = kind(&text) {
                    self.direct(text, kind)
                } else if self.mode == Mode::Source || backend::resembles_link(&text) {
                    return Err("Enter an HTTP(S) URL, magnet, v1 hash or .torrent path.".into());
                } else {
                    self.query = text;
                    self.mode = Mode::List;
                    self.find(1)?
                }
            }
            Mode::MediaUrl => {
                super::sniff(&text, None).map_err(|_| "Paste a valid HTTP or HTTPS URL.")?;
                self.media = text;
                self.mime.clear();
                self.mode = Mode::List;
                self.editor = Editor::default();
            }
            Mode::Mime => {
                self.mime = text;
                self.mode = Mode::List;
            }
            Mode::Number(i) => {
                let n = text.parse().map_err(|_| "Enter a whole number.")?;
                self.setting(i, Some(n))?;
            }
            Mode::Filename => self.submit()?,
            Mode::Digest => {
                if !text.is_empty()
                    && (text.len() != 64 || !text.bytes().all(|c| c.is_ascii_hexdigit()))
                {
                    return Err("Expected a 64-digit SHA-256 or an empty field.".into());
                }
                self.drafts[0].opts.sha256 = (!text.is_empty()).then_some(text);
                self.edit(Mode::Filename, self.name.clone());
            }
            _ => {}
        }
        Ok(())
    }
    fn step(&mut self, k: Key) -> Result<(), String> {
        let direction = match k {
            Key::Up | Key::Char('k') => -1,
            Key::Down | Key::Char('j') => 1,
            Key::PageUp => -8,
            Key::PageDown => 8,
            Key::Home => -100000,
            Key::End => 100000,
            _ => 0,
        };
        let advance =
            |at: usize, n: usize| at.saturating_add_signed(direction).min(n.saturating_sub(1));
        let menu_len = match self.mode {
            Mode::Suggestions => PICKS.len(),
            Mode::Batch => self.drafts.len(),
            Mode::Sort => SORTS.len(),
            Mode::Category => CATEGORIES.len(),
            _ => 0,
        };
        if menu_len > 0 {
            self.menu = advance(self.menu, menu_len);
            if k == Key::Enter {
                match self.mode {
                    Mode::Batch => return self.submit(),
                    Mode::Suggestions => self.query = PICKS[self.menu].into(),
                    Mode::Sort => self.sort = SORTS[self.menu],
                    Mode::Category => self.category = CATEGORIES[self.menu],
                    _ => {}
                }
                // A change of providers invalidates results. Never rerun the
                // previous title against a different set via a filter shortcut.
                if self.mode != Mode::Suggestions && self.reply.is_none() {
                    self.invalidate();
                    self.edit(Mode::Query, self.query.clone());
                    return Ok(());
                }
                self.mode = Mode::List;
                self.find(1)?;
            }
            return Ok(());
        }
        let tab = self.tab as usize;
        let pos = self.at[tab];
        let count = match self.tab {
            Tab::Search => self.hits().len(),
            Tab::Transfers => self.snapshot.jobs.len(),
            Tab::Indexers => self.backend.indexers.len(),
            Tab::Settings => SETTINGS.len(),
            Tab::Media => 0,
        };
        if direction != 0 {
            self.at[tab] = advance(pos, count);
            return Ok(());
        }
        match k {
            Key::Char('q') => self.quit = true,
            Key::Left => self.switch(TABS[(tab + TABS.len() - 1) % TABS.len()]),
            Key::Right => self.switch(TABS[(tab + 1) % TABS.len()]),
            Key::Char('/') => {
                self.edit_query();
            }
            Key::Char('a') => self.edit(Mode::Source, String::new()),
            Key::Char('t') => self.switch(Tab::Transfers),
            Key::Char('i') => self.switch(Tab::Indexers),
            Key::Char('m') => self.switch(Tab::Media),
            Key::Char(',') => self.switch(Tab::Settings),
            _ => match self.tab {
                Tab::Search => match k {
                    Key::Char('s') => {
                        self.menu = SORTS.iter().position(|x| *x == self.sort).unwrap_or(0);
                        self.mode = Mode::Sort
                    }
                    Key::Char('c') => {
                        self.menu = CATEGORIES
                            .iter()
                            .position(|x| *x == self.category)
                            .unwrap_or(0);
                        self.mode = Mode::Category
                    }
                    Key::Char('[') if self.page > 1 => self.find(self.page - 1)?,
                    Key::Char(']') => {
                        let more = self.reply.as_ref().is_some_and(|r| {
                            r.sources().iter().any(|s| {
                                s.count > 0
                                    && self
                                        .backend
                                        .indexers
                                        .iter()
                                        .any(|p| p.id == s.id && p.can_page)
                                    && (s.id != "torrentscsv" || s.next_cursor.is_some())
                            })
                        });
                        if more {
                            self.find(self.page + 1)?
                        } else {
                            self.notice = "No next page available.".into()
                        }
                    }
                    Key::Char(' ') if pos < count => {
                        let h = &self.hits()[pos];
                        if !h.available || self.added.contains(&h.selection) {
                            return Err("Unavailable or already added.".into());
                        }
                        if !self.marks.insert(pos) {
                            self.marks.remove(&pos);
                        }
                    }
                    Key::Enter if count == 0 => self.edit(Mode::Query, self.query.clone()),
                    Key::Enter | Key::Char('d') => self.review(k != Key::Enter)?,
                    _ => {}
                },
                Tab::Indexers => match k {
                    Key::Enter => {
                        self.edit_query();
                    }
                    Key::Char(' ') | Key::Char('d') => {
                        let mut p = self.prefs.clone();
                        if k == Key::Char('d') {
                            p.indexers = self
                                .backend
                                .indexers
                                .iter()
                                .filter(|i| i.enabled_by_default)
                                .map(|i| i.id.clone())
                                .collect()
                        } else {
                            let id = &self.backend.indexers[pos].id;
                            if p.indexers.contains(id) {
                                p.indexers.retain(|i| i != id)
                            } else {
                                p.indexers.push(id.clone())
                            }
                        }
                        self.update(p)?;
                        self.notice = "Indexer selection saved".into();
                    }
                    _ => {}
                },
                Tab::Transfers => {
                    if k == Key::Char('w') {
                        if self.snapshot.worker == "external" {
                            return Err("External worker mode · maglev run --watch".into());
                        }
                        return self.action(None, 0);
                    }
                    let Some(j) = self.snapshot.jobs.get(pos) else {
                        return Ok(());
                    };
                    let action = match k {
                        Key::Char('p') => Action::Pause,
                        Key::Char('r') => Action::Resume,
                        Key::Char('v') => Action::Verify,
                        Key::Char('x') => Action::Cancel,
                        Key::Char('d') => Action::Remove,
                        Key::Enter => match j.state {
                            State::Complete => Action::Verify,
                            State::Queued | State::Running => Action::Pause,
                            State::Failed | State::Paused => Action::Resume,
                            _ => return Ok(()),
                        },
                        _ => return Ok(()),
                    };
                    if matches!(action, Action::Remove | Action::Cancel) {
                        self.mode = Mode::Confirm(action, j.id)
                    } else {
                        self.action(Some(action), j.id)?
                    }
                }
                Tab::Media => match k {
                    Key::Enter => self.edit(Mode::MediaUrl, self.media.clone()),
                    Key::Char('h') => self.edit(Mode::Mime, self.mime.clone()),
                    Key::Char('d') if !self.media.is_empty() => {
                        self.direct(self.media.clone(), Kind::Http)
                    }
                    _ => {}
                },
                Tab::Settings => {
                    if matches!(k, Key::Enter | Key::Char(' ')) {
                        self.setting(pos, None)?
                    }
                }
            },
        }
        Ok(())
    }
    fn input(&mut self, event: Event) -> Result<(), String> {
        if let Some(stop) = &self.batch {
            if let Event::Key(key) = event {
                if key.code == Key::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    stop.cancel();
                    self.quit = true;
                } else if key.code == Key::Esc {
                    stop.cancel();
                    self.notice = "Stopping after the current item".into();
                }
            }
            return Ok(());
        }
        if let Event::Paste(text) = event {
            let text = text.trim();
            if text.chars().any(char::is_control) || text.len() > 8192 {
                return Err("Paste one line up to 8192 bytes.".into());
            }
            if self.mode == Mode::List {
                self.tab = Tab::Search;
                self.pending_query = None;
                self.edit(Mode::Query, String::new());
            }
            if self.mode.editing() {
                self.editor.insert(text)?
            }
            return Ok(());
        }
        let Event::Key(KeyEvent {
            code: k,
            modifiers,
            kind,
            ..
        }) = event
        else {
            return Ok(());
        };
        if kind == KeyEventKind::Release {
            return Ok(());
        }
        self.notice.clear();
        if modifiers.contains(KeyModifiers::CONTROL) {
            match k {
                Key::Char('c') => self.quit = true,
                Key::Char('u') if self.mode.editing() => self.editor = Editor::default(),
                Key::Char('p') if self.mode == Mode::Filename => {
                    let d = &mut self.drafts[0];
                    if !d.http && d.selection.is_none() {
                        d.opts.private = !d.opts.private
                    }
                }
                Key::Char('s') if self.mode == Mode::Filename && self.drafts[0].http => {
                    self.name = self.editor.value.clone();
                    self.edit(
                        Mode::Digest,
                        self.drafts[0].opts.sha256.clone().unwrap_or_default(),
                    )
                }
                _ => {}
            }
            return Ok(());
        }
        if self.mode == Mode::Help {
            let rows = crossterm::terminal::size()
                .map(|s| s.1)
                .unwrap_or(16)
                .saturating_sub(9);
            let max = view::HELP.len().saturating_sub(rows as usize);
            match k {
                Key::Up => self.help = self.help.saturating_sub(1),
                Key::Down => self.help = (self.help + 1).min(max),
                _ => {}
            }
            if matches!(k, Key::Esc | Key::Char('?' | 'q') | Key::Enter | Key::F(1)) {
                self.mode = self.previous;
            }
            return Ok(());
        }
        if k == Key::F(2) && matches!(self.mode, Mode::Query | Mode::List) {
            self.switch(Tab::Indexers);
            return Ok(());
        }
        if k == Key::F(1)
            || (k == Key::Char('?') && (!self.mode.editing() || self.editor.value.is_empty()))
        {
            self.help = 0;
            self.previous = self.mode;
            self.mode = Mode::Help;
            return Ok(());
        }
        if k == Key::Esc {
            match self.mode {
                Mode::Digest => self.edit(Mode::Filename, self.name.clone()),
                Mode::List if self.search.is_some() => {
                    self.invalidate();
                    self.notice = "Search cancelled".into()
                }
                Mode::List => self.switch(Tab::Search),
                Mode::Suggestions => self.edit(Mode::Query, String::new()),
                _ => {
                    self.mode = Mode::List;
                    self.drafts.clear();
                    self.editor = Editor::default();
                }
            }
            return Ok(());
        }
        if let Mode::Confirm(a, id) = self.mode {
            if matches!(k, Key::Char('y' | 'Y')) {
                return self.action(Some(a), id);
            }
            self.mode = Mode::List;
            return Ok(());
        }
        if matches!(k, Key::Tab | Key::BackTab)
            && matches!(self.mode, Mode::List | Mode::Query | Mode::MediaUrl)
        {
            let delta = if k == Key::BackTab { TABS.len() - 1 } else { 1 };
            self.switch(TABS[(self.tab as usize + delta) % TABS.len()]);
            return Ok(());
        }
        if self.mode.editing() {
            return if k == Key::Enter {
                self.accept()
            } else {
                self.editor.key(k)
            };
        }
        self.step(if let Key::Char(c) = k {
            Key::Char(c.to_ascii_lowercase())
        } else {
            k
        })
    }
}

fn classify(text: &str, mime: &str) -> String {
    let Ok(v) = super::sniff(text, Some(mime)) else {
        return "Invalid HTTP URL".into();
    };
    let description = match v["stream"].as_str() {
        Some("HLS") => "HLS playlist · saves the manifest only",
        Some("DASH") => "DASH playlist · saves the manifest only",
        _ if v["installer"] == true => "Application · verify before opening",
        _ => v["kind"].as_str().unwrap_or("Unknown"),
    };
    format!(
        "HTTP · {description} · {}",
        v["extension"].as_str().unwrap_or("no extension")
    )
}
struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        ratatui::restore();
    }
}
fn interact(app: &mut App, stop: mgl_engine::CancellationToken) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    let _restore = Restore;
    execute!(io::stdout(), EnableBracketedPaste)?;
    let start = Instant::now();
    let mut poll = start;
    let mut dirty = true;
    let mut controls_visible = false;
    while !app.quit && !stop.is_cancelled() {
        if !app.rx.is_empty() {
            app.receive();
            dirty = true;
        }
        if poll.elapsed() >= Duration::from_secs(1) {
            dirty |=
                app.tab == Tab::Transfers || app.mode == Mode::Query || app.tab == Tab::Settings;
            app.refresh();
            poll = Instant::now();
        }
        app.tick = if app.still || !app.prefs.motion {
            0
        } else {
            (start.elapsed().as_millis() / 100) as u64
        };
        if dirty || (app.tick > 0 && app.mode == Mode::Query) {
            let area = terminal.draw(|frame| view::draw(frame, app))?.area;
            controls_visible = view::fits(area.width, area.height);
            dirty = false;
        }
        if event::poll(Duration::from_millis(100))? {
            let e = event::read()?;
            dirty = true;
            // Never submit an invisible field or confirm a hidden operation.
            // Check both the last frame and the live size for queued resize events.
            let size = terminal.size()?;
            if !controls_visible || !view::fits(size.width, size.height) {
                let quit = matches!(&e, Event::Key(key)
                    if key.code == Key::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL));
                let stop_batch =
                    app.batch.is_some() && matches!(&e, Event::Key(key) if key.code == Key::Esc);
                if !quit && !stop_batch {
                    continue;
                }
            }
            if let Err(message) = app.input(e) {
                app.notice = message;
            }
        }
    }
    if let Some(task) = &app.search {
        task.abort()
    }
    Ok(())
}
pub(super) async fn run(cli: &super::Cli, options: &Options) -> io::Result<ExitCode> {
    if cli.json {
        return Ok(super::usage_error(
            "Use describe for noninteractive commands.",
        ));
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        let _ = writeln!(
            io::stderr(),
            "Use an interactive terminal or maglev --json describe."
        );
        return Ok(ExitCode::from(2));
    }
    let downloads = options
        .downloads
        .clone()
        .or_else(|| std::env::home_dir().map(|p| p.join("Downloads/Maglev")))
        .ok_or_else(|| io::Error::other("Set --downloads"))?;
    let mut app = App::open(
        cli.state_dir.clone(),
        downloads,
        options.external_worker,
        options.no_motion,
    )
    .map_err(io::Error::other)?;
    let stop = mgl_engine::CancellationToken::new();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut hang = signal(SignalKind::hangup())?;
        let mut term = signal(SignalKind::terminate())?;
        let token = stop.clone();
        tokio::spawn(async move {
            tokio::select! {_=hang.recv()=>{},_=term.recv()=>{}}
            token.cancel();
        });
    }
    let result = interact(&mut app, stop);
    app.backend.close().await;
    result.map(|_| ExitCode::SUCCESS)
}
