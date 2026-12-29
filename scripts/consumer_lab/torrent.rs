use anyhow::{Context, Result, ensure};
use mgl_engine::{
    CancellationToken, Engine, Request, Schedule, State,
    torrent::{
        Options,
        librqbit::{CreateTorrentOptions, ListenerMode, ListenerOptions, Session, SessionOptions},
    },
};
use std::{fs, net::SocketAddr, time::Duration};
use tokio::time::timeout;

fn local() -> SocketAddr {
    ([127, 0, 0, 1], 0).into()
}

#[tokio::main(worker_threads = 4)]
async fn main() -> Result<()> {
    let root = tempfile::tempdir()?;
    let origin = root.path().join("origin");
    let queue = root.path().join("private-state");
    let destination = root.path().join("received");
    fs::create_dir(&origin)?;
    let source = origin.join("sample.bin");
    let payload: Vec<u8> = (0u32..1_048_913)
        .map(|n| ((n.wrapping_mul(65713) ^ (n >> 7) ^ (n >> 16)) & 255) as u8)
        .collect();
    fs::write(&source, &payload)?;

    let seed = Session::new_with_opts(
        origin,
        SessionOptions {
            dht: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            disable_web_seeds: true,
            ipv4_only: true,
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: local(),
                ipv4_only: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await?;
    let (torrent, ready) = seed
        .create_and_serve_torrent(
            &source,
            CreateTorrentOptions {
                piece_length: Some(65_536),
                ..Default::default()
            },
        )
        .await?;
    timeout(Duration::from_secs(20), ready.wait_until_initialized()).await??;
    ensure!(ready.stats().finished);
    let address = seed.listen_addr().context("seed did not listen")?;
    ensure!(address.ip().is_loopback() && address.port() != 0);
    let request = Request::Torrent {
        source: torrent.as_magnet().to_string(),
        output: destination.clone(),
        options: Options {
            initial_peers: vec![address],
            listen: Some(local()),
            disable_dht: true,
            disable_trackers: true,
            disable_web_seeds: true,
            ..Default::default()
        },
    };
    let engine = Engine::open(&queue)?;
    let id = engine.enqueue(request, Schedule::default())?;
    ensure!(engine.status(id)?.state == State::Queued);
    drop(engine);

    let engine = Engine::open(&queue)?;
    timeout(
        Duration::from_secs(60),
        engine.run(CancellationToken::new(), false),
    )
    .await??;
    let job = engine.status(id)?;
    ensure!(
        job.state == State::Complete && !job.active,
        "job failed: {:?}",
        job.error
    );
    ensure!(job.downloaded == payload.len() as u64 && job.total == Some(job.downloaded));
    drop(engine);
    seed.stop().await;
    let received = destination.join("sample.bin");
    ensure!(fs::read(&received)? == payload, "payload mismatch");
    let engine = Engine::open(&queue)?;
    engine.verify(id).await?;
    let mut damaged = payload.clone();
    damaged[65_537] ^= 1;
    fs::write(&received, &damaged)?;
    ensure!(matches!(
        engine.verify(id).await,
        Err(mgl_engine::Error::Integrity)
    ));
    ensure!(fs::read(&received)? == damaged, "verify changed the file");
    fs::write(&received, &payload)?;
    engine.verify(id).await?;
    println!(
        "PASS magnet via one loopback TCP seed, persisted queue, {} bytes / 17 pieces identical, offline verification and corruption rejection",
        job.downloaded
    );
    Ok(())
}
