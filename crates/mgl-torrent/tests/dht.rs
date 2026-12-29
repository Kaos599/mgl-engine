//! A private BEP 5 fixture. A loopback UDP node is the only bootstrap node
//! and the sole source of the seed's TCP address. No persistent routing table.
use anyhow::{Context, Result, bail, ensure};
use mgl_torrent::librqbit::{
    AddTorrent, CreateTorrentOptions, DhtSessionConfig, ListenerOptions, Session, SessionOptions,
};
use std::{fs, net::SocketAddr, time::Duration};
use tokio::{net::UdpSocket, time::timeout};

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

// Read fixed-width fields from the known bencoded query shape emitted by
// this fork. In particular, transaction IDs are two opaque bytes.
fn after<'a>(packet: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let index = packet.windows(key.len()).rposition(|w| w == key)?;
    Some(&packet[index + key.len()..])
}

async fn bootstrap(socket: &UdpSocket, hash: &[u8; 20], seed: SocketAddr) -> Result<()> {
    ensure!(seed.ip() == local().ip() && seed.port() != 0);
    let mut id = *hash;
    // Only nodes close to the info hash receive the client's announce.
    id[19] ^= 1;
    let mut found = false;
    let mut looked_up = false;
    let mut buf = [0u8; 2048];
    loop {
        let (n, from) = socket.recv_from(&mut buf).await?;
        ensure!(from.ip().is_loopback());
        let packet = &buf[..n];
        let tid = after(packet, b"1:t2:")
            .and_then(|p| p.get(..2))
            .context("missing transaction ID")?;
        let mut reply = b"d1:rd2:id20:".to_vec();
        reply.extend(id);
        let announced = if after(packet, b"1:q9:find_node").is_some() {
            // Return our own node as the next hop. The initial bootstrap
            // address has no known ID until this response arrives.
            reply.extend(b"5:nodes26:");
            reply.extend(id);
            reply.extend([127, 0, 0, 1]);
            reply.extend(socket.local_addr()?.port().to_be_bytes());
            found = true;
            false
        } else if after(packet, b"1:q4:ping").is_some() {
            // The independent routing table maintenance task can ping after bootstrap.
            false
        } else if after(packet, b"1:q9:get_peers").is_some() {
            ensure!(found, "lookup preceded bootstrap");
            ensure!(after(packet, b"9:info_hash20:").is_some_and(|p| p.starts_with(hash)));
            reply.extend(b"5:token4:lab16:valuesl6:");
            reply.extend([127, 0, 0, 1]);
            reply.extend(seed.port().to_be_bytes());
            reply.push(b'e');
            looked_up = true;
            false
        } else if after(packet, b"1:q13:announce_peer").is_some() {
            ensure!(looked_up, "announce preceded get_peers");
            ensure!(after(packet, b"9:info_hash20:").is_some_and(|p| p.starts_with(hash)));
            ensure!(after(packet, b"5:token4:lab1").is_some(), "wrong token");
            ensure!(
                after(packet, b"4:porti51413e").is_some(),
                "wrong announce port"
            );
            true
        } else {
            bail!("unexpected DHT query {packet:?}");
        };
        reply.extend(b"e1:t2:");
        reply.extend(tid);
        reply.extend(b"1:y1:re");
        socket.send_to(&reply, from).await?;
        if announced {
            return Ok(());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn dht_bootstraps_discovers_seed_and_announces_locally() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let payload: Vec<u8> = (0..98_765).map(|i| (i % 251) as u8).collect();
    let input = dir.path().join("payload.bin");
    fs::write(&input, &payload)?;
    let seed = Session::new_with_opts(dir.path().to_owned(), options()).await?;
    let (created, original) = seed
        .create_and_serve_torrent(
            &input,
            CreateTorrentOptions {
                piece_length: Some(32768),
                ..Default::default()
            },
        )
        .await?;
    original.wait_until_initialized().await?;
    ensure!(original.stats().finished);
    let hash = original.info_hash();
    let peer = seed.listen_addr().context("missing seed address")?;

    let node = UdpSocket::bind(local()).await?;
    let mut config = options();
    config.dht = Some(DhtSessionConfig {
        bootstrap_addrs: Some(vec![node.local_addr()?.to_string()]),
        persistence: None,
        port: Some(0),
    });
    // Loopback listeners normally suppress announces. This is the advertised
    // port sent to the test node only. No connection is made to this port.
    config.listen.as_mut().unwrap().announce_port = Some(51413);
    let output = dir.path().join("receiver");
    let receiver = Session::new_with_opts(output.clone(), config).await?;
    let receive = async {
        let handle = receiver
            .add_torrent(AddTorrent::from_bytes(created.as_bytes()?), None)
            .await?
            .into_handle()
            .context("missing receiver handle")?;
        handle.wait_until_completed().await?;
        ensure!(handle.stats().finished);
        anyhow::Ok(())
    };
    timeout(Duration::from_secs(30), async {
        tokio::try_join!(bootstrap(&node, &hash.0, peer), receive)
    })
    .await
    .context("DHT peer discovery and transfer timed out")??;
    assert_eq!(fs::read(output.join("payload.bin"))?, payload);
    assert!(receiver.get_dht().unwrap().stats().routing_table_size > 0);
    tokio::join!(receiver.stop(), seed.stop());
    Ok(())
}
