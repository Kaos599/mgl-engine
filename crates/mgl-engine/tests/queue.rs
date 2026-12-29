use mgl_engine::*;
use std::{path::Path, time::Duration};

fn request(path: &Path) -> Request {
    #[cfg(feature = "http")]
    {
        Request::Http(http::Request {
            output: path.into(),
            url: "http://127.0.0.1:1/a?token=private".into(),
            ..Default::default()
        })
    }
    #[cfg(not(feature = "http"))]
    {
        Request::Torrent {
            output: path.into(),
            source: "magnet:?xt=urn:btih:0123456789012345678901234567890123456789".into(),
            options: Default::default(),
        }
    }
}
fn setup() -> (tempfile::TempDir, Engine, Id) {
    let root = tempfile::tempdir().unwrap();
    let e = Engine::open(root.path().join("state")).unwrap();
    let id = e
        .enqueue(request(&root.path().join("out")), Schedule::default())
        .unwrap();
    (root, e, id)
}

#[test]
fn reservation_survives_restart() {
    let (root, e, id) = setup();
    let mut events = e.subscribe();
    e.pause(id).unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(Event::Changed(Job {
            state: State::Paused,
            ..
        }))
    ));
    drop(e);
    let e = Engine::open(root.path().join("state")).unwrap();
    assert_eq!(e.status(id).unwrap().state, State::Paused);
    let dest = root.path().join("out");
    assert!(matches!(
        e.enqueue(request(&dest), Schedule::default()),
        Err(Error::Conflict)
    ));
    assert!(
        !serde_json::to_string(&e.list().unwrap())
            .unwrap()
            .contains("token=private")
    );
    e.cancel(id).unwrap();
    assert!(matches!(e.resume(id), Err(Error::InvalidState)));
    e.remove(id).unwrap();
    assert!(matches!(e.status(id), Err(Error::Missing)));
    assert!(e.enqueue(request(&dest), Schedule::default()).unwrap() > id);
}

#[tokio::test]
async fn recover_interrupted_worker_and_preserve_pause() {
    let (root, e, id) = setup();
    let other = e
        .enqueue(
            request(&root.path().join("other")),
            Schedule {
                priority: 4,
                not_before: 4_000_000_000,
            },
        )
        .unwrap();
    let db = rusqlite::Connection::open(root.path().join("state/queue.sqlite3")).unwrap();
    db.execute("UPDATE jobs SET active=1,state='running'", [])
        .unwrap();
    e.pause(id).unwrap();
    assert!(e.remove(id).is_err());
    e.run(CancellationToken::new(), false).await.unwrap();
    assert_eq!(e.list().unwrap()[0].id, other);
    assert_eq!(e.status(other).unwrap().state, State::Queued);
    assert_eq!(e.status(id).unwrap().state, State::Paused);
    assert_eq!(e.stats().unwrap().active, 0);
}

#[tokio::test(start_paused = true)]
async fn damaged_record_never_starts() {
    let (root, e, id) = setup();
    let db = rusqlite::Connection::open(root.path().join("state/queue.sqlite3")).unwrap();
    db.execute(
        "UPDATE jobs SET request=replace(request,'out','altered')",
        [],
    )
    .unwrap();
    // Immediate completion must wake the scheduler with no virtual time
    // advancing to its next progress tick, even for a rejected request.
    let before = tokio::time::Instant::now();
    e.run(CancellationToken::new(), false).await.unwrap();
    assert_eq!(before.elapsed(), Duration::ZERO);
    assert_eq!(e.status(id).unwrap().error.as_deref(), Some("corrupt"));
    assert!(!root.path().join("altered").exists());
}

#[tokio::test]
async fn unsupported_protocol_left_in_queue() {
    let (root, e, id) = setup();
    let db = rusqlite::Connection::open(root.path().join("state/queue.sqlite3")).unwrap();
    let other = if !cfg!(feature = "torrent") {
        "torrent"
    } else if !cfg!(feature = "http") {
        "http"
    } else {
        "future"
    };
    db.execute("UPDATE jobs SET protocol=?1", [other]).unwrap();
    e.run(CancellationToken::new(), false).await.unwrap();
    assert_eq!(e.status(id).unwrap().state, State::Queued);
}

#[test]
fn corrupt_database_fails_closed() {
    let (root, e, _) = setup();
    drop(e);
    let db = root.path().join("state/queue.sqlite3");
    std::fs::write(&db, b"interrupted header").unwrap();
    assert!(Engine::open(root.path().join("state")).is_err());
    assert_eq!(std::fs::read(db).unwrap(), b"interrupted header");
}

#[tokio::test]
async fn exclusive_worker_and_concurrent_controls() {
    let (root, e, id) = setup();
    let peer = Engine::open(root.path().join("state")).unwrap();
    peer.configure(Config {
        offline: true,
        ..Default::default()
    })
    .unwrap();
    let stop = CancellationToken::new();
    let token = stop.clone();
    let worker = tokio::spawn(async move { peer.run(token, true).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(matches!(
        e.run(CancellationToken::new(), false).await,
        Err(Error::Busy)
    ));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..15 {
                    let _ = e.pause(id);
                    let _ = e.resume(id);
                }
            });
        }
        s.spawn(|| e.cancel(id).unwrap());
    });
    stop.cancel();
    worker.await.unwrap().unwrap();
    assert_eq!(e.status(id).unwrap().state, State::Cancelled);
}

#[cfg(unix)]
#[test]
fn public_or_linked_state_is_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("outside");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Engine::open(&dir).is_err());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let link = root.path().join("link");
    symlink(&dir, &link).unwrap();
    assert!(Engine::open(link).is_err());
    assert!(!dir.join("queue.sqlite3").exists());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn cancellation_is_terminal(ops in proptest::collection::vec(0u8..3,1..25)){
        let (_root,e,id)=setup();
        let mut cancelled=false;
        for op in ops{
            match op{0=>{let _=e.pause(id);},1=>{let _=e.resume(id);},_=>{e.cancel(id).unwrap();cancelled=true;}}
            proptest::prop_assert_eq!(e.status(id).unwrap().state==State::Cancelled,cancelled);
        }
    }
}

#[test]
fn cannot_create_directories_inside_reserved_outputs() {
    let (root, e, _) = setup();
    let output = root.path().join("out");
    assert!(matches!(
        e.enqueue(request(&output.join("item")), Schedule::default()),
        Err(Error::Conflict)
    ));
    assert!(!output.exists());
}

#[test]
fn partial_updates_preserve_offline_and_reject_unsplittable_limits() {
    let (root, owner, _) = setup();
    let other = Engine::open(root.path().join("state")).unwrap();
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        s.spawn(|| {
            gate.wait();
            owner
                .update_config(ConfigPatch {
                    offline: Some(true),
                    ..Default::default()
                })
                .unwrap();
        });
        gate.wait();
        other
            .update_config(ConfigPatch {
                parallelism: Some(3),
                ..Default::default()
            })
            .unwrap();
    });
    let expected = Config {
        offline: true,
        parallelism: 3,
        ..Default::default()
    };
    assert_eq!(owner.config().unwrap(), expected);
    assert!(matches!(
        other.update_config(ConfigPatch {
            download_bps: Some(2),
            ..Default::default()
        }),
        Err(Error::InvalidInput)
    ));
    assert_eq!(other.config().unwrap(), expected);
}

#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
#[test]
fn case_aliases_cannot_create_overlapping_reservations() {
    let (root, e, _) = setup();
    for path in ["OUT", "OUT/payload.bin"] {
        assert!(matches!(
            e.enqueue(request(&root.path().join(path)), Schedule::default()),
            Err(Error::Conflict)
        ));
    }
    assert!(!root.path().join("OUT").exists());
}

#[cfg(feature = "http")]
#[tokio::test]
async fn recovery_finishes_cancelled_http_cleanup() {
    let (root, e, id) = setup();
    let dir = root.path().join("state");
    let stage = dir.join(format!("http-{id}"));
    std::fs::create_dir(&stage).unwrap();
    let db = rusqlite::Connection::open(dir.join("queue.sqlite3")).unwrap();
    db.execute(
        "UPDATE jobs SET state='cancelled', active=1 WHERE id=?1",
        [id],
    )
    .unwrap();
    let mut events = e.subscribe();
    e.run(CancellationToken::new(), false).await.unwrap();
    assert!(!stage.exists());
    // Repeat with a crash between clearing active and retiring the metadata.
    std::fs::create_dir(&stage).unwrap();
    e.run(CancellationToken::new(), false).await.unwrap();
    assert!(!stage.exists());
    assert!(matches!(
        events.try_recv(),
        Ok(Event::Changed(Job {
            state: State::Cancelled,
            active: false,
            ..
        }))
    ));
}
