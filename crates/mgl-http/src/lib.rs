#![recursion_limit = "512"]
//! HTTP(S) file downloads extracted from Maglev v1.8.
pub mod boost;
pub mod config;
pub mod error;
pub mod http_dl;
mod maglev_tls;
pub mod meta;
#[cfg(unix)]
mod moves;
#[cfg(windows)]
#[path = "windows.rs"]
mod moves;
/// Confirmation of file publication by the host.
pub mod receipts;
mod relocate;
use mgl_policy::scheduler;
pub mod sort;
use mgl_policy as storage_guard;
pub mod takeover;
pub mod timing;
mod transfer_instance;
pub mod types;

use error::{EngineError, ErrorCode};
use http_dl::rules::Pacer;
use parking_lot::Mutex;
use std::num::NonZeroU32;
const STARTUP_HOLD: &str = scheduler::TAG_STARTUP;

/// Association stored when an external link resolver adds a child download.
#[derive(Debug, Clone)]
pub struct Child {
    pub file_key: String,
    pub download_id: String,
    pub transfer_instance: Option<String>,
}

/// A rate budget that may be shared by several download managers.
#[derive(Default)]
pub struct Session {
    pacer: Mutex<Pacer>,
    limit: std::sync::atomic::AtomicU32,
}

impl Session {
    pub fn set_download_bps(&self, bps: u32) {
        self.limit.store(bps, std::sync::atomic::Ordering::Relaxed);
    }
    pub fn get_download_bps(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.limit.load(std::sync::atomic::Ordering::Relaxed))
    }
    async fn prepare_for_download(&self, bytes: NonZeroU32) {
        if let Some(limit) = self.get_download_bps() {
            let wait = self.pacer.lock().reserve(
                std::time::Instant::now(),
                bytes.get() as u64,
                limit.get() as u64,
            );
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
    }
}

pub use http_dl::driver::task::{
    discard, download, download_with_session, Error, Progress, Request,
};

/// Maglev runs a multi-thread scheduler. A current-thread SDK host cannot
/// hand its task to a spare worker. Use synchronous I/O there instead of
/// panicking in Tokio's block_in_place. Prefer multi-thread for slow disks.
fn file_io<R>(operation: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(operation),
        _ => operation(),
    }
}
