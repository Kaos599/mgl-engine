//! Each admitted record owns a lifetime across retries and restarts.
//! The source keeps the success after removal. Only the consumer's commit retires it.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Lifetime {
    key: String,
    phase: Phase,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
enum Phase {
    // A pre-receipt torrent without historical evidence awaits its initial check.
    Checking,
    Active,
    Waiting,
    Seen,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Book {
    rows: BTreeMap<String, Lifetime>,
    pub(crate) pending: Vec<String>,
    // The Android publication receipt may already be durable when Remove
    // wins the race with its JNI confirmation. Do not retain or reuse the id.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    detached: BTreeSet<String>,
    // Only an unavailable Android lookup needs this evidence. Match a later
    // root against generation-specific fingerprints without retaining paths.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unresolved: BTreeMap<String, Vec<[u8; 20]>>,
    // A restored receipt can still earn credit, but never a late notification.
    #[serde(skip)]
    pub(crate) live: BTreeSet<String>,
    pub(crate) unavailable: bool,
}

/// Poll projection of a persisted book. Only waiting rows need a generation
/// alongside the transfer ID. Retired owners never authorize cleanup.
pub(crate) struct Outbox {
    pub(crate) pending: Vec<String>,
    pub(crate) live: BTreeSet<String>,
    waiting: BTreeMap<String, String>,
    pub(crate) settled: Vec<String>,
    unavailable: bool,
}

#[cfg(test)]
impl Outbox {
    pub(crate) fn key(&self, id: &str) -> Option<&str> {
        self.waiting.get(id).map(String::as_str)
    }
}

pub(crate) fn unavailable() -> crate::EngineError {
    crate::EngineError::internal("Download history isn't available yet.")
}

impl Book {
    pub(crate) fn unknown() -> Self {
        Self {
            unavailable: true,
            ..Self::default()
        }
    }

    /// Validate persisted receipt ownership before any delivery or acknowledgement.
    pub(crate) fn valid(&self, source: char) -> bool {
        let valid_key = |k: &str| {
            k.len() == 33
                && k.starts_with(source)
                && k.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        };
        let pending: BTreeSet<_> = self.pending.iter().collect();
        let mut owned = BTreeSet::new();
        pending.len() == self.pending.len()
            && self.pending.iter().all(|key| valid_key(key))
            && self
                .detached
                .iter()
                .all(|key| valid_key(key) && !pending.contains(key) && owned.insert(key))
            && self.unresolved.iter().all(|(key, ancestors)| {
                !ancestors.is_empty()
                    && (self.detached.contains(key)
                        || self
                            .rows
                            .values()
                            .any(|row| row.phase == Phase::Waiting && &row.key == key))
            })
            && self.rows.iter().all(|(id, row)| {
                !id.is_empty()
                    && valid_key(&row.key)
                    && owned.insert(&row.key)
                    && (row.phase == Phase::Seen || !pending.contains(&row.key))
            })
    }

    pub(crate) fn register(&mut self, id: &str, baseline: bool, source: &str) {
        if self.rows.contains_key(id) || self.unavailable {
            return;
        }
        let mut bytes = [0; 16];
        if getrandom::fill(&mut bytes).is_err() {
            self.unavailable = true;
            return;
        }
        let key = format!("{source}{:032x}", u128::from_ne_bytes(bytes));
        let phase = if baseline { Phase::Seen } else { Phase::Active };
        self.rows.insert(id.to_owned(), Lifetime { key, phase });
    }

    fn register_legacy(&mut self, id: &str) {
        if self.rows.contains_key(id) {
            return;
        }
        self.register(id, false, "t");
        if let Some(row) = self.rows.get_mut(id) {
            row.phase = Phase::Checking;
        }
    }

    pub(crate) fn outbox(&self) -> Outbox {
        let mut waiting = BTreeMap::new();
        let mut settled = Vec::new();
        for (id, row) in &self.rows {
            match row.phase {
                Phase::Waiting => {
                    waiting.insert(id.clone(), row.key.clone());
                }
                Phase::Seen => settled.push(id.clone()),
                Phase::Checking | Phase::Active => {}
            }
        }
        Outbox {
            waiting,
            settled,
            pending: self.pending.clone(),
            live: self.live.clone(),
            unavailable: self.unavailable,
        }
    }

    pub(crate) fn key(&self, id: &str) -> Option<&str> {
        self.rows.get(id).map(|row| row.key.as_str())
    }

    pub(crate) fn remove(&mut self, id: &str) {
        if let Some(row) = self.rows.remove(id) {
            if row.phase == Phase::Waiting {
                self.live.remove(&row.key);
                self.detached.insert(row.key);
            }
        }
    }

    pub(crate) fn finish(
        &mut self,
        id: &str,
        staging: &Staging,
        session: &Path,
        folder: &Path,
    ) -> bool {
        // Preserve the original obligation before losing the path on Remove.
        // A later lookup may return the other Android storage location.
        let private = !matches!(staging, Staging::Direct) && private_staging(session, folder);
        if !self.complete(id, private || staging.needs_copy(folder)) {
            return false;
        }
        if !private && matches!(staging, Staging::Unknown) {
            let key = &self.rows[id].key;
            let ancestors = folder.ancestors().map(|p| fingerprint(key, p)).collect();
            self.unresolved.insert(key.clone(), ancestors);
        }
        true
    }

    /// Only revisit ambiguous completions. A definite staging decision must
    /// survive later default changes and still requires Android publication.
    pub(crate) fn resolve(&mut self, staging: &Staging) -> bool {
        let Staging::Root(root) = staging else {
            return false;
        };
        if self.unavailable || self.unresolved.is_empty() {
            return false;
        }
        for (key, ancestors) in std::mem::take(&mut self.unresolved) {
            self.live.remove(&key);
            if !ancestors.contains(&fingerprint(&key, root)) {
                self.deliver(&key);
            }
        }
        true
    }

    pub(crate) fn complete(&mut self, id: &str, staged: bool) -> bool {
        let Some(row) = self.rows.get_mut(id) else {
            return false;
        };
        if !matches!(row.phase, Phase::Active | Phase::Checking) {
            return false;
        }
        self.live.insert(row.key.clone());
        row.phase = if staged {
            Phase::Waiting
        } else {
            self.pending.push(row.key.clone());
            Phase::Seen
        };
        true
    }

    pub(crate) fn deliver(&mut self, key: &str) -> bool {
        if !self.detached.remove(key) {
            let Some(row) = self
                .rows
                .values_mut()
                .find(|r| r.key == key && r.phase == Phase::Waiting)
            else {
                return false;
            };
            row.phase = Phase::Seen;
        }
        self.unresolved.remove(key);
        self.pending.push(key.to_owned());
        true
    }

    pub(crate) fn ack_many(&mut self, keys: &[String]) -> bool {
        let mut changed = false;
        for key in keys {
            changed |= self.ack(key);
        }
        changed
    }

    fn ack(&mut self, key: &str) -> bool {
        let Some(i) = self.pending.iter().position(|k| k == key) else {
            return false;
        };
        self.pending.remove(i);
        self.live.remove(key);
        true
    }
}

/// Android can restore staged rows even when the current default is direct.
/// Only the app's own staging directory and its descendants need publication.
#[derive(Clone)]

pub(crate) enum Staging {
    Direct,
    Root(PathBuf),
    Unknown,
}

impl Staging {
    pub(crate) fn needs_copy(&self, folder: &Path) -> bool {
        match self {
            Self::Direct => false,
            Self::Root(root) => staged(root, folder),
            // A failed platform lookup must never credit an unpublished file.
            Self::Unknown => true,
        }
    }
}

/// StorageManager.sessionDir and the fallback staging directory are siblings.
/// The external app directory can be on a different volume or unavailable.
/// Match the owning package as well as the Android directory components.
fn private_staging(session: &Path, folder: &Path) -> bool {
    let Some(files) = session.parent() else {
        return false;
    };
    if !files.ends_with("files") || !files.is_absolute() {
        return false;
    }
    if staged(&files.join("Staging"), folder) {
        return true;
    }
    let Some(package) = files.parent().and_then(Path::file_name) else {
        return false;
    };
    let external = Path::new("Android/data")
        .join(package)
        .join("files/Download/Staging");
    // On shared storage, Android/data must start at the volume root.
    // A user directory can contain an identical nested directory tree.
    if let Ok(relative) = folder.strip_prefix("/storage") {
        let mut parts = relative.components();
        if parts
            .next()
            .is_some_and(|part| part.as_os_str() == "emulated")
        {
            parts.next();
        }
        return parts.as_path().starts_with(external);
    }
    // Other Android mount layouts may not be readable during restore.
    folder
        .ancestors()
        .any(|root| root.ends_with(&external) && staged(root, folder))
}

fn fingerprint(key: &str, path: &Path) -> [u8; 20] {
    use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
    let mut h = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    h.update(key.as_bytes());
    h.update(path.as_os_str().as_encoded_bytes());
    h.finish().as_ref().try_into().unwrap()
}

fn staged(root: &Path, folder: &Path) -> bool {
    folder.starts_with(root)
        && !folder
            .components()
            .any(|part| part == std::path::Component::ParentDir)
}
