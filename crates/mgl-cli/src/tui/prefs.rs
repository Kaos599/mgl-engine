//! Session-independent defaults. Credentials and searches never enter this file.
use super::*;
use mgl_engine::{ConfigPatch, Error};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub(super) struct Prefs {
    pub indexers: Vec<String>,
    pub segments: u32,
    pub seed: bool,
    pub private: bool,
    pub limit: usize,
    pub timeout: u64,
    pub include_dead: bool,
    pub motion: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            indexers: mgl_engine::search::PROVIDERS
                .iter()
                .filter(|p| p.enabled_by_default && !p.adult)
                .map(|p| p.id.into())
                .collect(),
            segments: 4,
            seed: false,
            private: false,
            limit: 50,
            timeout: 8,
            include_dead: false,
            motion: true,
        }
    }
}
#[derive(clap::Args)]
pub(crate) struct Changes {
    /// Replace the selected sources with these IDs, separated by commas.
    #[arg(long, value_delimiter = ',')]
    indexer: Option<Vec<String>>,
    /// Disable all terminal indexers. CLI search still uses its own options.
    #[arg(long, conflicts_with = "indexer")]
    clear_indexers: bool,
    /// Parallel HTTP segments (1–32).
    #[arg(long)]
    segments: Option<u32>,
    /// Continue seeding new torrents after completion.
    #[arg(long)]
    seed: Option<bool>,
    /// Private discovery for new manually supplied torrents.
    #[arg(long)]
    private: Option<bool>,
    /// Results per indexer (1–100).
    #[arg(long)]
    limit: Option<usize>,
    /// Seconds per indexer (1–60).
    #[arg(long)]
    timeout: Option<u64>,
    #[arg(long)]
    include_dead: Option<bool>,
    /// Animate the train and skyline.
    #[arg(long)]
    motion: Option<bool>,
    /// Restore the terminal defaults.
    #[arg(long)]
    reset: bool,
}
impl Prefs {
    fn validate(&self) -> mgl_engine::Result<()> {
        if !(1..=32).contains(&self.segments)
            || !(1..=100).contains(&self.limit)
            || !(1..=60).contains(&self.timeout)
            || self.indexers.len() > 64
            || self
                .indexers
                .iter()
                .enumerate()
                .any(|(i, id)| self.indexers[..i].contains(id) || !valid_id(id))
        {
            return Err(Error::InvalidInput);
        }
        Ok(())
    }
    pub fn load(dir: &Path) -> mgl_engine::Result<Self> {
        let prefs: Self = match std::fs::read(dir.join("terminal.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::InvalidInput)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        prefs.validate()?;
        Ok(prefs)
    }
    pub fn save(&self, dir: &Path) -> mgl_engine::Result<()> {
        self.validate()?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(tmp.as_file(), self).map_err(|_| Error::InvalidInput)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join("terminal.json"))
            .map_err(|e| e.error)?;
        Ok(())
    }
}
fn valid_id(id: &str) -> bool {
    if let Some(name) = id.strip_prefix("torznab:") {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    } else {
        mgl_engine::search::PROVIDERS
            .iter()
            .any(|p| !p.adult && p.id == id)
    }
}
pub(crate) fn preferences(dir: &Path, c: Changes) -> mgl_engine::Result<serde_json::Value> {
    let mut p = if c.reset {
        Prefs::default()
    } else {
        Prefs::load(dir)?
    };
    let mut save = c.reset;
    if c.clear_indexers {
        p.indexers.clear();
        save = true;
    } else if let Some(ids) = c.indexer {
        p.indexers = ids;
        save = true;
    }
    macro_rules! change{($($f:ident),*)=>{$(if let Some(v)=c.$f{p.$f=v;save=true;})*}}
    change!(
        segments,
        seed,
        private,
        timeout,
        limit,
        include_dead,
        motion
    );
    if save {
        p.save(dir)?
    }
    Ok(serde_json::json!(p))
}

pub(super) const SETTINGS: [&str; 12] = [
    "Parallel downloads",
    "Download cap · B/s",
    "Upload cap · B/s",
    "Offline mode",
    "HTTP segments",
    "Seed after download",
    "Private manual torrents",
    "Results per indexer",
    "Timeout · seconds",
    "Include zero seeds",
    "Train animation",
    "Search indexers",
];
pub(super) const NOTES: [&str; 12] = [
    "1–64 simultaneous jobs. Applies to the whole queue.",
    "0 means unlimited. Allow at least 16 KiB/s per torrent slot.",
    "0 means unlimited. Allow at least 16 KiB/s per torrent slot.",
    "Hold transfers and stop new searches. Paused jobs stay paused.",
    "1–32 segments per new HTTP download.",
    "Keep sharing new torrents until cancelled or the worker stops.",
    "Restrict discovery on new pasted torrents. Indexer privacy always applies.",
    "1–100 results from each selected source.",
    "1–60 seconds before an indexer times out.",
    "Show torrents with zero reported seeders.",
    "Turn motion off for a static train and skyline.",
    "Pick exactly which indexers receive your searches.",
];
fn toggle(b: bool) -> String {
    if b { "On" } else { "Off" }.into()
}
impl App {
    pub(super) fn values(&self) -> [String; 12] {
        let c = self.snapshot.config;
        let p = &self.prefs;
        [
            c.parallelism.to_string(),
            c.download_bps.to_string(),
            c.upload_bps.to_string(),
            toggle(c.offline),
            p.segments.to_string(),
            toggle(p.seed),
            toggle(p.private),
            p.limit.to_string(),
            p.timeout.to_string(),
            toggle(p.include_dead),
            toggle(p.motion),
            format!("{} enabled", p.indexers.len()),
        ]
    }
    pub(super) fn update(&mut self, mut p: Prefs) -> Result<(), String> {
        p.indexers.sort_by_key(|id| {
            self.backend
                .indexers
                .iter()
                .position(|x| &x.id == id)
                .unwrap_or(usize::MAX)
        });
        p.save(&self.state)
            .map_err(|_| "Could not save settings. Check the value and directory.")?;
        if self.prefs.indexers != p.indexers
            || self.prefs.timeout != p.timeout
            || self.prefs.limit != p.limit
            || self.prefs.include_dead != p.include_dead
        {
            self.invalidate();
        }
        self.prefs = p;
        Ok(())
    }
    pub(super) fn setting(&mut self, index: usize, value: Option<u32>) -> Result<(), String> {
        let c = self.snapshot.config;
        let mut p = self.prefs.clone();
        let mut patch = ConfigPatch::default();
        if matches!(index, 0..=2 | 4 | 7 | 8) && value.is_none() {
            self.edit(Mode::Number(index), self.values()[index].clone());
            return Ok(());
        }
        let n = value.unwrap_or(0);
        let maximum = match index {
            0 => Some(64),
            4 => Some(32),
            7 => Some(100),
            8 => Some(60),
            _ => None,
        };
        if let Some(max) = maximum.filter(|&max| !(1..=max).contains(&n)) {
            return Err(format!("Choose a value from 1 to {max}."));
        }
        match index {
            0 => patch.parallelism = Some(n.try_into().map_err(|_| "Choose 1 to 64.")?),
            1 | 2 => {
                let speed = n;
                if index == 1 {
                    patch.download_bps = Some(speed)
                } else {
                    patch.upload_bps = Some(speed)
                }
            }
            3 => patch.offline = Some(!c.offline),
            4 => p.segments = n,
            5 => p.seed = !p.seed,
            6 => p.private = !p.private,
            7 => p.limit = n as usize,
            8 => p.timeout = n.into(),
            9 => p.include_dead = !p.include_dead,
            10 => p.motion = !p.motion,
            _ => {
                self.tab = Tab::Indexers;
                return Ok(());
            }
        }
        if index < 4 {
            self.snapshot.config = self.backend.configure(patch)?;
            if self.snapshot.config.offline {
                self.invalidate();
            }
        } else {
            self.update(p)?;
        }
        self.mode = Mode::List;
        self.notice = "Settings saved".into();
        Ok(())
    }
}
