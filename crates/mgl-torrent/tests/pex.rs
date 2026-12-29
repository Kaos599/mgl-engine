//! Exercise BEP 10/11 over TCP. A synthetic loopback peer exchanges addresses
//! only. The receiver has no other way to learn the real seed's address.
use anyhow::{Context, Result, bail, ensure};
use mgl_torrent::librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
};
use std::{fs, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};

fn local() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

fn options() -> SessionOptions {
    SessionOptions {
        listen: Some(ListenerOptions {
            listen_addr: local(),
            ipv4_only: true,
            ..Default::default()
        }),
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        disable_web_seeds: true,
        ipv4_only: true,
        ..Default::default()
    }
}

async fn extension(peer: &mut TcpStream, id: u8, payload: &[u8]) -> Result<()> {
    peer.write_u32(u32::try_from(payload.len() + 2)?).await?;
    peer.write_all(&[20, id]).await?;
    peer.write_all(payload).await?;
    Ok(())
}

async fn handshake(addr: SocketAddr, hash: &[u8; 20], restricted: bool) -> Result<TcpStream> {
    let mut peer = TcpStream::connect(addr).await?;
    let mut hello = [0; 68];
    hello[..20].copy_from_slice(b"\x13BitTorrent protocol");
    hello[25] = 0x10; // BEP 10 extension bit
    hello[28..48].copy_from_slice(hash);
    hello[48..].fill(42);
    hello[66..].copy_from_slice(&peer.local_addr()?.port().to_be_bytes());
    peer.write_all(&hello).await?;
    peer.read_exact(&mut hello).await?;
    ensure!(&hello[28..48] == hash && hello[25] & 0x10 != 0);
    let len = peer.read_u32().await?;
    ensure!((2..=4096).contains(&len));
    let mut message = vec![0; len as usize];
    peer.read_exact(&mut message).await?;
    ensure!(message.starts_with(&[20, 0]), "missing extension handshake");
    // The fork reserves extension 1 for ut_pex. It advertises 0 when
    // discovery is restricted, even for otherwise public metainfo.
    let expected = if restricted {
        b"6:ut_pexi0e"
    } else {
        b"6:ut_pexi1e"
    };
    ensure!(
        message.windows(expected.len()).any(|w| w == expected),
        "unexpected ut_pex negotiation"
    );
    Ok(peer)
}

fn compact(buf: &mut Vec<u8>, addr: SocketAddr) {
    assert_eq!(addr.ip(), local().ip());
    buf.extend([127, 0, 0, 1]);
    buf.extend(addr.port().to_be_bytes());
}

#[derive(Clone, Copy, Debug)]
enum Swarm {
    Public,
    PrivateMetainfo,
    RestrictedDiscovery,
}

async fn exercise(swarm: Swarm) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("payload.bin");
    let payload: Vec<_> = (0..98765).map(|i| (i % 251) as u8).collect();
    fs::write(&input, &payload)?;
    let seed = Session::new_with_opts(dir.path().to_owned(), options()).await?;
    let (mut created, source) = seed
        .create_and_serve_torrent(
            &input,
            CreateTorrentOptions {
                piece_length: Some(32768),
                ..Default::default()
            },
        )
        .await?;
    source.wait_until_initialized().await?;
    ensure!(source.stats().finished);
    let restricted = !matches!(swarm, Swarm::Public);
    created.meta.info.data.private = matches!(swarm, Swarm::PrivateMetainfo);
    let output = dir.path().join("receiver");
    let receiver = Session::new_with_opts(output.clone(), options()).await?;
    let handle = receiver
        .add_torrent(
            AddTorrent::from_bytes(created.as_bytes()?),
            Some(AddTorrentOptions {
                private_discovery: matches!(swarm, Swarm::RestrictedDiscovery),
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .context("missing receiver")?;
    handle.wait_until_initialized().await?;
    let mut peer = handshake(
        receiver.listen_addr().unwrap(),
        &handle.info_hash().0,
        restricted,
    )
    .await?;
    extension(&mut peer, 0, ENABLE).await?;
    let live = handle.live().context("receiver is not live")?;
    let seen = live.stats_snapshot().peer_stats.seen;
    let dropped = TcpListener::bind(local()).await?;
    let forbidden = TcpListener::bind(local()).await?;
    let mut pex = b"d5:added6:".to_vec();
    compact(
        &mut pex,
        if restricted {
            forbidden.local_addr()?
        } else {
            seed.listen_addr().unwrap()
        },
    );
    pex.extend(b"7:dropped6:");
    compact(&mut pex, dropped.local_addr()?);
    pex.push(b'e');
    // Deliberately send PEX even when disabled. A later extension handshake
    // provides a processing barrier on the same ordered TCP stream.
    extension(&mut peer, 1, &pex).await?;
    extension(&mut peer, 0, b"d1:v9:processede").await?;
    let check = async {
        if restricted {
            while !live
                .per_peer_stats_snapshot(Default::default())
                .peers
                .values()
                .any(|p| p.client_name.as_deref() == Some("processed"))
            {
                sleep(Duration::from_millis(10)).await;
            }
            ensure!(
                live.stats_snapshot().peer_stats.seen == seen,
                "restricted PEX added a peer"
            );
            ensure!(!handle.stats().finished);
        } else {
            handle.wait_until_completed().await?;
            ensure!(handle.stats().finished);
            assert_eq!(fs::read(output.join("payload.bin"))?, payload);
        }
        tokio::join!(receiver.stop(), seed.stop());
        anyhow::Ok(())
    };
    tokio::select! {
        biased;
        _ = dropped.accept() => bail!("connected to a dropped PEX peer"),
        _ = forbidden.accept() => bail!("accepted PEX on a restricted torrent"),
        result = check => result,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn pex_respects_private_flags_and_only_connects_to_added_peers() -> Result<()> {
    for swarm in [
        Swarm::PrivateMetainfo,
        Swarm::RestrictedDiscovery,
        Swarm::Public,
    ] {
        timeout(Duration::from_secs(20), exercise(swarm))
            .await
            .with_context(|| format!("PEX timeout for {swarm:?}"))??;
    }
    Ok(())
}

// The remote peer chooses ID 7 independently of the fork's local ID 1.
const ENABLE: &[u8] = b"d1:md6:ut_pexi7eee";
const DISABLE: &[u8] = b"d1:md6:ut_pexi0eee";

// Keep the socket alive for the fork's ten-second initial send interval.
// A PEX message encoded with ID zero would look like a second handshake.
async fn observe(
    peer: &mut TcpStream,
    mut expected: Option<SocketAddr>,
    received: &tokio::sync::Notify,
) -> Result<()> {
    let (mut read, mut write) = peer.split();
    let keep_alive = async {
        loop {
            write.write_u32(0).await?;
            sleep(Duration::from_secs(2)).await;
        }
    };
    let messages = async {
        loop {
            let len = read.read_u32().await?;
            ensure!(len <= 4096);
            let mut msg = vec![0; len as usize];
            read.read_exact(&mut msg).await?;
            if msg.first() != Some(&20) {
                continue;
            }
            let addr = expected
                .take()
                .context("disabled or duplicate PEX delivery")?;
            ensure!(msg.starts_with(&[20, 7]), "wrong remote extension ID");
            let mut added = b"5:added6:".to_vec();
            compact(&mut added, addr);
            ensure!(msg.windows(added.len()).any(|w| w == added));
            received.notify_one();
        }
    };
    tokio::select! {
        result = keep_alive => result,
        result = messages => result,
    }
}

async fn outbound() -> Result<()> {
    use mgl_torrent::librqbit::{create_torrent, spawn_utils::BlockingSpawner};
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("payload.bin");
    fs::write(&input, [4u8; 29_876])?;
    let created = create_torrent(
        &input,
        CreateTorrentOptions::default(),
        &BlockingSpawner::new(1),
    )
    .await?;
    let known = TcpListener::bind(local()).await?;
    let candidate = known.local_addr()?;
    let session = Session::new_with_opts(dir.path().join("receiver"), options()).await?;
    let handle = session
        .add_torrent(
            AddTorrent::from_bytes(created.as_bytes()?),
            Some(AddTorrentOptions {
                initial_peers: Some(vec![candidate]),
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .context("missing receiver")?;
    handle.wait_until_initialized().await?;
    // The local peer exchange task only advertises live outgoing connections.
    let (mut outgoing, _) = known.accept().await?;
    let hash = handle.info_hash();
    let mut hello = [0; 68];
    outgoing.read_exact(&mut hello).await?;
    ensure!(hello[28..48] == hash.0);
    hello[20..28].fill(0); // This peer only speaks the base protocol.
    hello[48..].fill(24);
    outgoing.write_all(&hello).await?;

    let addr = session.listen_addr().unwrap();
    let mut disabled = handshake(addr, &hash.0, false).await?;
    extension(&mut disabled, 0, DISABLE).await?;
    // ID zero withdraws metadata responses too. The local extension ID
    // for receiving the request is still 3.
    extension(&mut disabled, 0, b"d1:md11:ut_metadatai0eee").await?;
    extension(&mut disabled, 3, b"d8:msg_typei0e5:piecei0ee").await?;
    let mut withdrawn = handshake(addr, &hash.0, false).await?;
    extension(&mut withdrawn, 0, ENABLE).await?;
    extension(&mut withdrawn, 0, DISABLE).await?;
    let mut enabled = handshake(addr, &hash.0, false).await?;
    extension(&mut enabled, 0, ENABLE).await?;
    extension(&mut enabled, 0, ENABLE).await?;
    // Updating metadata alone must preserve the previously advertised PEX ID.
    extension(&mut enabled, 0, b"d1:md11:ut_metadatai5eee").await?;

    let received = tokio::sync::Notify::new();
    let window = async {
        received.notified().await;
        // Allow a duplicate sender or a peer that withdrew its ID to fire.
        sleep(Duration::from_secs(1)).await;
        anyhow::Ok(())
    };
    tokio::select! {
        biased;
        result = observe(&mut outgoing, None, &received) => result?,
        result = observe(&mut disabled, None, &received) => result?,
        result = observe(&mut withdrawn, None, &received) => result?,
        result = observe(&mut enabled, Some(candidate), &received) => result?,
        result = window => result?,
    }
    // A cancelled sender cannot treat an unsent update as delivered.
    // Re-enable after the first interval and require the unchanged peer.
    extension(&mut withdrawn, 0, ENABLE).await?;
    let again = tokio::sync::Notify::new();
    tokio::select! {
        result = observe(&mut outgoing, None, &again) => result?,
        result = observe(&mut withdrawn, Some(candidate), &again) => result?,
        _ = again.notified() => (),
    }
    session.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn outbound_pex_obeys_negotiated_ids_and_withdrawals() -> Result<()> {
    timeout(Duration::from_secs(45), outbound()).await?
}
