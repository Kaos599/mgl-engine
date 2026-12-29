//! rqbit may still be in synchronous filesystem code when its task is cancelled.
//! A handle can also outlive the session, so ownership follows individual I/O
//! calls, never the lifetime of a torrent or an arbitrary grace interval.
use anyhow::{Context, Result, ensure};
use librqbit::{
    ManagedTorrentShared, TorrentMetadata,
    storage::{
        BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage,
        filesystem::FilesystemStorageFactory,
    },
};
use std::{
    any::TypeId,
    fs::File,
    io::IoSlice,
    path::Path,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::oneshot;

struct Lease {
    closed: AtomicBool,
    // Fields drop in declaration order. Wake the waiter only after unlocking.
    _lock: File,
    _drained: oneshot::Sender<()>,
}

struct Owner(Arc<Lease>);

impl Drop for Owner {
    fn drop(&mut self) {
        // This also runs if the caller drops the transfer future mid-shutdown.
        self.0.closed.store(true, Ordering::Release);
    }
}

pub(super) struct Output {
    owner: Owner,
    drained: oneshot::Receiver<()>,
    #[cfg(test)]
    before_resize: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Output {
    pub fn new(lock: File) -> Self {
        let (tx, drained) = oneshot::channel();
        Self {
            owner: Owner(Arc::new(Lease {
                closed: AtomicBool::new(false),
                _lock: lock,
                _drained: tx,
            })),
            drained,
            #[cfg(test)]
            before_resize: None,
        }
    }

    pub fn factory(&self) -> BoxStorageFactory {
        Factory {
            lease: Arc::downgrade(&self.owner.0),
            #[cfg(test)]
            before_resize: self.before_resize.clone(),
        }
        .boxed()
    }

    pub async fn drain(self) {
        drop(self.owner);
        // Closing the last sender, including all in-flight operations, is the signal.
        let _ = self.drained.await;
    }
}

#[derive(Clone)]
struct Factory {
    lease: Weak<Lease>,
    #[cfg(test)]
    before_resize: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Factory {
    fn enter(&self) -> Result<Arc<Lease>> {
        let lease = self.lease.upgrade().context("torrent storage closed")?;
        ensure!(
            !lease.closed.load(Ordering::Acquire),
            "torrent storage closed"
        );
        Ok(lease)
    }

    fn wrap(&self, inner: Box<dyn TorrentStorage>) -> Guarded {
        Guarded {
            gate: self.clone(),
            inner,
        }
    }
}

impl StorageFactory for Factory {
    type Storage = Guarded;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> Result<Guarded> {
        let _lease = self.enter()?;
        Ok(self.wrap(Box::new(
            FilesystemStorageFactory::default().create(shared, metadata)?,
        )))
    }

    fn is_type_id(&self, id: TypeId) -> bool {
        FilesystemStorageFactory::default().is_type_id(id)
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

struct Guarded {
    gate: Factory,
    inner: Box<dyn TorrentStorage>,
}

// Keep the original filesystem backend, including vectored I/O, lazy opens,
// selected file checks and handoffs between initializing, paused and live states.
impl TorrentStorage for Guarded {
    fn init(&mut self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.init(shared, metadata)
    }

    fn pread_exact(&self, id: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.pread_exact(id, offset, buf)
    }

    fn pwrite_all(&self, id: usize, offset: u64, buf: &[u8]) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.pwrite_all(id, offset, buf)
    }

    fn pwrite_all_vectored(&self, id: usize, offset: u64, bufs: [IoSlice<'_>; 2]) -> Result<usize> {
        let _lease = self.gate.enter()?;
        self.inner.pwrite_all_vectored(id, offset, bufs)
    }

    fn ensure_file_length(&self, id: usize, length: u64) -> Result<()> {
        let _lease = self.gate.enter()?;
        #[cfg(test)]
        if let Some(before) = &self.gate.before_resize {
            before();
        }
        self.inner.ensure_file_length(id, length)
    }

    fn remove_file(&self, id: usize, filename: &Path) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.remove_file(id, filename)
    }

    fn check_selected_file(&self, id: usize, filename: &Path) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.check_selected_file(id, filename)
    }

    fn remove_selected_file(&self, id: usize, filename: &Path) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.remove_selected_file(id, filename)
    }

    fn remove_directory_if_empty(&self, path: &Path) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.remove_directory_if_empty(path)
    }

    fn close_file(&self, id: usize) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.inner.close_file(id)
    }

    fn detach_after_failure(&self) -> bool {
        let Ok(_lease) = self.gate.enter() else {
            return false;
        };
        self.inner.detach_after_failure()
    }

    fn open_retry(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> Result<Box<dyn TorrentStorage>> {
        let _lease = self.gate.enter()?;
        Ok(Box::new(
            self.gate.wrap(self.inner.open_retry(shared, metadata)?),
        ))
    }

    fn take(&self) -> Result<Box<dyn TorrentStorage>> {
        let _lease = self.gate.enter()?;
        Ok(Box::new(self.gate.wrap(self.inner.take()?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CancellationToken, Options, storage, transfer};
    use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};
    use std::{
        fs,
        sync::{Mutex, mpsc},
        time::Duration,
    };
    use tokio::{sync::Notify, time::timeout};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_initializer_keeps_lock_until_resize_returns() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("payload");
        fs::write(&src, [1u8; 17000])?;
        let created = create_torrent(
            &src,
            CreateTorrentOptions {
                piece_length: Some(16384),
                ..Default::default()
            },
            &BlockingSpawner::new(1),
        )
        .await?;
        let torrent = dir.path().join("payload.torrent");
        fs::write(&torrent, created.as_bytes()?)?;
        let dest = dir.path().join("dest");
        let output = dest.clone();
        let started = Arc::new(Notify::new());
        let notify = started.clone();
        let (resume, blocked) = mpsc::channel();
        let blocked = Mutex::new(blocked);
        let token = CancellationToken::new();
        let cancel = token.clone();
        let mut job = tokio::spawn(async move {
            let opts = Options {
                disable_dht: true,
                disable_trackers: true,
                disable_web_seeds: true,
                listen: Some("127.0.0.1:0".parse()?),
                ..Default::default()
            };
            transfer(
                torrent.to_str().unwrap(),
                &output,
                &opts,
                |_| {},
                token,
                |_| {},
                |file| {
                    let mut output = Output::new(file);
                    output.before_resize = Some(Arc::new(move || {
                        notify.notify_one();
                        // Suspend the actual initializer inside its synchronous resize call.
                        // A deadline prevents a failed test from hanging the runtime.
                        let _ = blocked
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(20));
                    }));
                    output
                },
            )
            .await
        });

        timeout(Duration::from_secs(10), started.notified()).await?;
        cancel.cancel();
        // This exceeds the session's one-second shutdown delay.
        assert!(
            timeout(Duration::from_millis(1300), &mut job)
                .await
                .is_err()
        );
        assert!(storage::lock(&dest).is_err());
        resume.send(())?;
        let result = timeout(Duration::from_secs(10), job).await??;
        assert_eq!(result.unwrap_err().to_string(), "cancelled");
        let _next = storage::lock(&dest)?;
        assert_eq!(fs::metadata(dest.join("payload"))?.len(), 17000);
        Ok(())
    }

    #[test]
    fn dropping_transfer_closes_admission_even_with_an_active_writer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let owner = Output::new(storage::lock(dir.path())?);
        let gate = Factory {
            lease: Arc::downgrade(&owner.owner.0),
            before_resize: None,
        };
        let writer = gate.enter()?;
        drop(owner);
        assert!(gate.enter().is_err());
        assert!(storage::lock(dir.path()).is_err());
        drop(writer);
        let _next = storage::lock(dir.path())?;
        assert!(gate.enter().is_err());
        Ok(())
    }
}
