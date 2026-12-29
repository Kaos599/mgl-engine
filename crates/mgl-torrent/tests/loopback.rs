//! A real local seeder. No public tracker, DHT, web seed or LAN discovery.
use anyhow::Result;
use mgl_torrent::{
    CancellationToken, Options, download,
    librqbit::{
        AddTorrent, AddTorrentOptions, ConnectionOptions, CreateTorrentOptions, ListenerMode,
        ListenerOptions, Session, SessionOptions,
    },
    verify,
};
use std::{
    fs,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

fn local() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}
fn offline() -> Options {
    Options {
        disable_dht: true,
        disable_trackers: true,
        disable_web_seeds: true,
        listen: Some(local()),
        ..Default::default()
    }
}

struct Seed {
    dir: tempfile::TempDir,
    session: Arc<Session>,
    torrent: String,
    magnet: String,
    data: Vec<u8>,
}

fn local_session(mode: ListenerMode) -> SessionOptions {
    SessionOptions {
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        disable_web_seeds: true,
        ipv4_only: true,
        connect: Some(ConnectionOptions {
            enable_tcp: mode.tcp_enabled(),
            ..Default::default()
        }),
        listen: Some(ListenerOptions {
            mode,
            listen_addr: local(),
            ipv4_only: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

impl Seed {
    async fn new() -> Result<Self> {
        Self::with_mode(ListenerMode::TcpOnly).await
    }

    async fn with_mode(mode: ListenerMode) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("payload.bin");
        let data: Vec<_> = (0..393_311).map(|x| (x % 251) as u8).collect();
        fs::write(&input, &data)?;
        let session = Session::new_with_opts(dir.path().to_owned(), local_session(mode)).await?;
        let (created, torrent) = session
            .create_and_serve_torrent(
                &input,
                CreateTorrentOptions {
                    piece_length: Some(32 * 1024),
                    ..Default::default()
                },
            )
            .await?;
        torrent.wait_until_initialized().await?;
        assert!(torrent.stats().finished);
        let path = dir.path().join("payload.torrent");
        fs::write(&path, created.as_bytes()?)?;
        Ok(Self {
            dir,
            session,
            torrent: path.to_string_lossy().to_string(),
            magnet: created.as_magnet().to_string(),
            data,
        })
    }
    fn settings(&self) -> Options {
        Options {
            initial_peers: vec![self.session.listen_addr().unwrap()],
            sequential: true,
            only_files: Some(vec![0]),
            priority: vec![0],
            ..offline()
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn magnet_metadata_and_transfer_then_repair_bad_piece() -> Result<()> {
    let seed = Seed::new().await?;
    let dest = seed.dir.path().join("receiver");
    let opts = seed.settings();
    let total = AtomicU64::new(0);
    timeout(
        Duration::from_secs(30),
        download(
            &seed.magnet,
            &dest,
            &opts,
            |p| total.store(p.downloaded, Ordering::Relaxed),
            CancellationToken::new(),
        ),
    )
    .await??;
    assert_eq!(total.load(Ordering::Relaxed), seed.data.len() as u64);
    let file = dest.join("payload.bin");
    assert_eq!(fs::read(&file)?, seed.data);
    verify(&seed.magnet, &dest, &opts).await?;
    let mut broken = seed.data.clone();
    broken[99] ^= 1;
    fs::write(&file, &broken)?;
    assert!(verify(&seed.magnet, &dest, &opts).await.is_err());
    assert_eq!(fs::read(&file)?, broken);
    timeout(
        Duration::from_secs(30),
        download(&seed.magnet, &dest, &opts, |_| {}, CancellationToken::new()),
    )
    .await??;
    assert_eq!(fs::read(&file)?, seed.data);
    seed.session.stop().await;
    // No live peer left. Metadata and payload are both reused.
    timeout(
        Duration::from_secs(8),
        download(
            &seed.magnet,
            &dest,
            &offline(),
            |_| {},
            CancellationToken::new(),
        ),
    )
    .await??;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torrent_file_interrupted_and_resumed() -> Result<()> {
    let seed = Seed::new().await?;
    let dest = seed.dir.path().join("receiver");
    let opts = Options {
        download_bps: 65536,
        ..seed.settings()
    };
    let cancel = CancellationToken::new();
    let done = AtomicU64::new(0);
    let result = timeout(
        Duration::from_secs(20),
        download(
            &seed.torrent,
            &dest,
            &opts,
            |p| {
                if p.downloaded > 0 {
                    done.store(p.downloaded, Ordering::Relaxed);
                    cancel.cancel();
                }
            },
            cancel.clone(),
        ),
    )
    .await?;
    assert!(result.is_err());
    assert!((1..seed.data.len() as u64).contains(&done.load(Ordering::Relaxed)));
    assert!(verify(&seed.torrent, &dest, &opts).await.is_err());
    timeout(
        Duration::from_secs(25),
        download(
            &seed.torrent,
            &dest,
            &seed.settings(),
            |_| {},
            CancellationToken::new(),
        ),
    )
    .await??;
    verify(&seed.torrent, &dest, &opts).await?;
    assert_eq!(fs::read(dest.join("payload.bin"))?, seed.data);
    seed.session.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refuses_unowned_files_and_invalid_cache() -> Result<()> {
    let seed = Seed::new().await?;
    let dest = seed.dir.path().join("receiver");
    fs::create_dir(&dest)?;
    let payload = dest.join("payload.bin");
    fs::write(&payload, b"protected")?;
    for corrupted in [false, true] {
        if corrupted {
            fs::write(dest.join(".mgl.resume"), b"invalid")?;
        }
        assert!(
            download(
                &seed.torrent,
                &dest,
                &offline(),
                |_| {},
                CancellationToken::new()
            )
            .await
            .is_err()
        );
        assert_eq!(fs::read(&payload)?, b"protected");
    }
    seed.session.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_before_completion_and_lose_seed() -> Result<()> {
    use tokio::io::AsyncReadExt;
    let seed = Seed::new().await?;
    let dest = seed.dir.path().join("stream");
    let cancel = CancellationToken::new();
    let opts = Options {
        download_bps: 65536,
        ..seed.settings()
    };
    let (send, receive) = tokio::sync::oneshot::channel();
    let transfer = mgl_torrent::download_with_handle(
        &seed.torrent,
        &dest,
        &opts,
        |_| {},
        cancel.clone(),
        |handle| {
            let _ = send.send(handle);
        },
    );
    let read = async {
        let torrent = receive.await?;
        let mut reader = torrent.clone().stream(0).await?;
        let mut chunk = [0u8; 16384];
        reader.read_exact(&mut chunk).await?;
        assert_eq!(chunk[..], seed.data[..chunk.len()]);
        drop(reader);
        seed.session.stop().await;
        assert!(!torrent.stats().finished);
        cancel.cancel();
        anyhow::Ok(())
    };
    let (result, read) = timeout(Duration::from_secs(25), async {
        tokio::join!(transfer, read)
    })
    .await?;
    read?;
    assert!(result.is_err());
    assert!(verify(&seed.torrent, &dest, &opts).await.is_err());
    Ok(())
}

#[tokio::test]
async fn exact_piece_multiple_has_no_empty_tail_hash() -> Result<()> {
    use mgl_torrent::librqbit::{create_torrent, spawn_utils::BlockingSpawner};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("exact.bin");
    fs::write(&path, vec![4u8; 65536])?;
    let torrent = create_torrent(
        &path,
        CreateTorrentOptions {
            piece_length: Some(32768),
            ..Default::default()
        },
        &BlockingSpawner::new(1),
    )
    .await?;
    assert_eq!(torrent.as_info().info.data.pieces.as_ref().len(), 40);
    Ok(())
}

// Exercise the vendored uTP writer and its ring buffer without a TCP seed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn utp_only_loopback_matches_payload() -> Result<()> {
    let seed = Seed::with_mode(ListenerMode::UtpOnly).await?;
    let dest = seed.dir.path().join("utp-receiver");
    fs::create_dir(&dest)?;
    let receiver =
        Session::new_with_opts(dest.clone(), local_session(ListenerMode::UtpOnly)).await?;
    let transfer = receiver
        .add_torrent(
            AddTorrent::from_bytes(fs::read(&seed.torrent)?),
            Some(AddTorrentOptions {
                initial_peers: Some(vec![seed.session.listen_addr().unwrap()]),
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .unwrap();
    timeout(Duration::from_secs(30), transfer.wait_until_completed()).await??;
    assert_eq!(fs::read(dest.join("payload.bin"))?, seed.data);
    receiver.stop().await;
    seed.session.stop().await;
    Ok(())
}

// The third peer only knows the relay. Its complete payload proves that
// seeding actually happened after the relay finished its own download.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_completes_when_upload_ratio_is_met() -> Result<()> {
    let seed = Seed::new().await?;
    let relay = seed.dir.path().join("relay");
    let dest = seed.dir.path().join("receiver");
    let addr = std::net::TcpListener::bind(local())?.local_addr()?;
    let opts = Options {
        listen: Some(addr),
        seed: true,
        seed_ratio_limit: 1.0,
        seed_time_limit_mins: 10,
        ..seed.settings()
    };
    let receiver = Options {
        initial_peers: vec![addr],
        ..offline()
    };
    let ready = tokio::sync::Notify::new();
    let uploaded = AtomicU64::new(0);
    let share = download(
        &seed.torrent,
        &relay,
        &opts,
        |p| {
            uploaded.store(p.uploaded, Ordering::Relaxed);
            if p.total > 0 && p.downloaded == p.total {
                ready.notify_one();
            }
        },
        CancellationToken::new(),
    );
    let receive = async {
        ready.notified().await;
        download(
            &seed.torrent,
            &dest,
            &receiver,
            |_| {},
            CancellationToken::new(),
        )
        .await
    };
    timeout(Duration::from_secs(30), async {
        tokio::try_join!(share, receive)
    })
    .await??;
    assert!(uploaded.load(Ordering::Relaxed) >= seed.data.len() as u64);
    assert_eq!(fs::read(dest.join("payload.bin"))?, seed.data);
    assert_eq!(fs::read(relay.join("payload.bin"))?, seed.data);
    seed.session.stop().await;
    Ok(())
}
