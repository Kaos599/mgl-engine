// Exercise the same observation order as the vendored torrent waiters.
#[path = "../../../vendor/librqbit/src/torrent_state/notification.rs"]
mod notification;

use std::task::{Context, Waker};
use tokio::sync::Notify;

#[test]
fn broadcast_after_state_read_is_visible_on_first_poll() {
    let notify = Notify::new();
    let mut finished = false;
    let (snapshot, changed) = notification::observe(&notify, || {
        let snapshot = finished;
        // Simulate the final piece landing just after the state lock is released.
        finished = true;
        notify.notify_waiters();
        snapshot
    });
    assert!(!snapshot && finished);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(std::pin::pin!(changed).poll(&mut cx).is_ready());
    // A later waiter must still wait for the next broadcast.
    assert!(std::pin::pin!(notify.notified()).poll(&mut cx).is_pending());
}
