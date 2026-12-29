//! Run via compare.py. Each process creates one fresh loopback seed and receiver.
use anyhow::{Result, ensure};
use librqbit::{CreateTorrentOptions, ListenerOptions, ManagedTorrent, Session, SessionOptions};
#[cfg(feature = "engine")]
use mgl_torrent::librqbit;
use std::{
    fs,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

fn listener() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

fn session() -> SessionOptions {
    SessionOptions {
        listen: Some(ListenerOptions {
            listen_addr: listener(),
            ipv4_only: true,
            ..Default::default()
        }),
        disable_trackers: true,
        disable_web_seeds: true,
        dht: None,
        disable_local_service_discovery: true,
        ipv4_only: true,
        ..Default::default()
    }
}

async fn completed(handle: Arc<ManagedTorrent>, start: Instant) -> Result<(u128, u128)> {
    handle.wait_until_initialized().await?;
    let initialized = start.elapsed().as_micros();
    // For a complete local recheck the adapter can already be draining
    // and pausing its session when this observer first gets polled.
    if !handle.stats().finished {
        handle.wait_until_completed().await?;
    }
    ensure!(handle.stats().finished);
    Ok((initialized, start.elapsed().as_micros()))
}

#[tokio::main(worker_threads = 3)]
async fn main() -> Result<()> {
    let mib: usize = std::env::args().nth(1).unwrap().parse()?;
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("payload");
    let dest = temp.path().join("receiver");
    let meta = temp.path().join("seed.torrent");
    let data: Vec<u8> = (0..mib * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    fs::write(&input, &data)?;
    let seed = Session::new_with_opts(temp.path().to_owned(), session()).await?;
    let (torrent, handle) = seed
        .create_and_serve_torrent(
            &input,
            CreateTorrentOptions {
                piece_length: Some(256 * 1024),
                ..Default::default()
            },
        )
        .await?;
    handle.wait_until_initialized().await?;
    ensure!(handle.stats().finished);
    fs::write(&meta, torrent.as_bytes()?)?;
    let peer = seed.listen_addr().unwrap();
    let (init_us, completion_us, return_us) = receive(&dest, &meta, Some(peer)).await?;
    ensure!(fs::read(dest.join("payload"))? == data);
    seed.stop().await;
    // A new session must recheck the receiver without a seed or discovery.
    let (restart_us, reverified_us, _) = receive(&dest, &meta, None).await?;
    ensure!(fs::read(dest.join("payload"))? == data);
    println!(
        "{{\"initialized_us\":{init_us},\"verified_us\":{completion_us},\"returned_us\":{return_us},\"restarted_us\":{restart_us},\"reverified_us\":{reverified_us}}}"
    );
    Ok(())
}

async fn receive(
    dest: &std::path::Path,
    meta: &std::path::Path,
    peer: Option<SocketAddr>,
) -> Result<(u128, u128, u128)> {
    let start = Instant::now();
    let (init_us, completion_us) = timeout(Duration::from_secs(180), async {
        #[cfg(not(feature = "engine"))]
        {
            fs::create_dir_all(dest)?;
            let session = Session::new_with_opts(dest.to_owned(), session()).await?;
            let opts = librqbit::AddTorrentOptions {
                initial_peers: peer.map(|addr| vec![addr]),
                overwrite: peer.is_none(),
                ..Default::default()
            };
            let handle = session
                .add_torrent(
                    librqbit::AddTorrent::from_bytes(fs::read(meta)?),
                    Some(opts),
                )
                .await?
                .into_handle()
                .unwrap();
            handle.set_maglev_no_seed(true);
            let result = completed(handle, start).await;
            session.stop().await;
            result
        }
        #[cfg(feature = "engine")]
        {
            let opts = mgl_torrent::Options {
                initial_peers: peer.into_iter().collect(),
                listen: Some(listener()),
                disable_dht: true,
                disable_trackers: true,
                disable_web_seeds: true,
                ..Default::default()
            };
            let (tx, rx) = tokio::sync::oneshot::channel();
            let transfer = mgl_torrent::download_with_handle(
                meta.to_str().unwrap(),
                dest,
                &opts,
                |_| {},
                mgl_torrent::CancellationToken::new(),
                |handle| {
                    let _ = tx.send(handle);
                },
            );
            let (_, time) =
                tokio::try_join!(transfer, async { completed(rx.await?, start).await })?;
            anyhow::Ok(time)
        }
    })
    .await??;
    let return_us = start.elapsed().as_micros();
    Ok((init_us, completion_us, return_us))
}
