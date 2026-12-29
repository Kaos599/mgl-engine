use tokio::sync::{Notify, futures::Notified};

/// Snapshot the broadcast count before reading state. Tokio remembers calls to
/// notify_waiters() from creation of the future, even before its first poll.
pub(super) fn observe<T>(notify: &Notify, read: impl FnOnce() -> T) -> (T, Notified<'_>) {
    let changed = notify.notified();
    (read(), changed)
}
