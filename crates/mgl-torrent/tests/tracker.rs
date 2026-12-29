//! The receiver learns the only seed address from a real HTTP announce.
//! No DHT, LAN discovery, web seeds or external tracker endpoints.
use anyhow::{Context, Result, bail, ensure};
use mgl_torrent::{
    CancellationToken, Options, download,
    librqbit::{
        AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerMode, ListenerOptions,
        Session, SessionOptions, create_torrent, spawn_utils::BlockingSpawner,
    },
    verify,
};
use std::{fs, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

fn local() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

// BEP 3 passes the raw 20-byte info hash in the query, not a UTF-8 string.
fn encoded(hash: &[u8]) -> String {
    let mut out = String::new();
    for &byte in hash {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

async fn announce(stream: TcpStream, hash: &[u8; 20], seed: SocketAddr) -> Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let query = line
        .strip_prefix("GET /announce?")
        .and_then(|s| s.strip_suffix(" HTTP/1.1\r\n"))
        .context("unexpected tracker request")?;
    let fields: Vec<_> = query.split('&').collect();
    for value in ["event=started", "compact=1", "fixture=local"] {
        ensure!(fields.contains(&value), "missing {value}");
    }
    let expected = format!("info_hash={}", encoded(hash));
    ensure!(fields.contains(&expected.as_str()), "unexpected info hash");
    loop {
        line.clear();
        ensure!(
            reader.read_line(&mut line).await? > 0,
            "short tracker request"
        );
        if line == "\r\n" {
            break;
        }
    }

    // Compact IPv4 format, four address octets followed by a big-endian port.
    ensure!(seed.ip() == local().ip() && seed.port() != 0);
    let mut body = b"d8:intervali3600e5:peers6:\x7f\x00\x00\x01".to_vec();
    body.extend_from_slice(&seed.port().to_be_bytes());
    body.push(b'e');
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let stream = reader.get_mut();
    stream.write_all(headers.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.shutdown().await?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum Swarm {
    PublicHash,
    RestrictedMagnet,
    PrivateMetainfo,
}

async fn exercise(swarm: Swarm) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sample.bin");
    let data: Vec<_> = (0..99_993).map(|i| (i % 251) as u8).collect();
    fs::write(&file, &data)?;
    let seed = Session::new_with_opts(
        dir.path().to_owned(),
        SessionOptions {
            dht: None,
            disable_local_service_discovery: true,
            disable_trackers: true,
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
    let tracker = TcpListener::bind(local()).await?;
    let url = format!("http://{}/announce?fixture=local", tracker.local_addr()?);
    let forbidden = TcpListener::bind(local()).await?;
    let alternate = format!("http://{}/other", forbidden.local_addr()?);
    let mut created = create_torrent(
        &file,
        CreateTorrentOptions {
            piece_length: Some(32768),
            ..Default::default()
        },
        &BlockingSpawner::new(1),
    )
    .await?;
    if matches!(swarm, Swarm::PrivateMetainfo) {
        // The v1 private flag restricts discovery to the primary announce URL,
        // even if the announce list would supply another tracker first.
        created.meta.info.data.private = true;
        created.meta.announce = Some(url.as_bytes().into());
        created.meta.announce_list = vec![vec![alternate.as_bytes().into()]];
    }
    let bytes = created.as_bytes()?;
    let handle = seed
        .add_torrent(
            AddTorrent::from_bytes(bytes.clone()),
            Some(AddTorrentOptions {
                overwrite: true,
                output_folder: Some(dir.path().to_str().context("fixture path")?.to_owned()),
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .context("missing seed handle")?;
    handle.wait_until_initialized().await?;
    ensure!(handle.stats().finished);
    let seed_addr = seed.listen_addr().context("missing seed listener")?;
    let hash = handle.info_hash();

    let mut opts = Options {
        disable_dht: true,
        disable_web_seeds: true,
        listen: Some(local()),
        ..Default::default()
    };
    if !matches!(swarm, Swarm::PublicHash) {
        // Neither the extra tracker nor the explicit initial peer should be used.
        opts.trackers.push(alternate);
        opts.initial_peers.push(forbidden.local_addr()?);
    }
    let source = match swarm {
        Swarm::PublicHash => {
            // Public bare hashes must use caller-supplied trackers for metadata too.
            opts.trackers.push(url);
            hash.as_string()
        }
        Swarm::RestrictedMagnet => {
            // Even public metadata must respect a private marker from an indexer.
            let mut magnet = url::Url::parse(&format!("magnet:?xt=urn:btih:{}", hash.as_string()))?;
            magnet
                .query_pairs_mut()
                .append_pair("tr", &url)
                .append_pair("x.maglev.private", "1");
            magnet.to_string()
        }
        Swarm::PrivateMetainfo => {
            let metainfo = dir.path().join("private.torrent");
            fs::write(&metainfo, bytes)?;
            metainfo.to_str().context("fixture path")?.to_owned()
        }
    };
    let output = dir.path().join("receiver");
    let transfer = download(&source, &output, &opts, |_| {}, CancellationToken::new());
    // Keep the client polled while the tracker reads the request. Accepting
    // the TCP connection can precede the client writing its first byte.
    let mut announces = 0;
    let serve = async {
        loop {
            let (stream, remote) = tracker.accept().await?;
            ensure!(remote.ip().is_loopback());
            announce(stream, &hash.0, seed_addr).await?;
            announces += 1;
        }
    };
    tokio::select! {
        biased;
        _ = forbidden.accept() => bail!("unexpected discovery endpoint contacted"),
        failure = serve => return failure,
        result = transfer => result?,
    }
    // A private lookup discards the metadata peers and must ask again for data.
    let required = if matches!(swarm, Swarm::RestrictedMagnet) {
        2
    } else {
        1
    };
    ensure!(announces >= required, "only {announces} announces");
    assert_eq!(fs::read(output.join("sample.bin"))?, data);
    verify(&source, &output, &opts).await?;
    seed.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_and_restricted_tracker_discovery() -> Result<()> {
    // Don't mutate global environment variables inside a multithreaded test.
    // A configured HTTP proxy must never receive these synthetic announces.
    let vars = ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"];
    if vars.iter().any(|key| std::env::var_os(key).is_some()) {
        let mut child = std::process::Command::new(std::env::current_exe()?);
        for key in vars {
            child.env_remove(key);
        }
        let status = child
            .args([
                "--exact",
                "public_and_restricted_tracker_discovery",
                "--nocapture",
            ])
            .status()?;
        ensure!(status.success(), "tracker fixture failed in child");
        return Ok(());
    }
    for swarm in [
        Swarm::PublicHash,
        Swarm::RestrictedMagnet,
        Swarm::PrivateMetainfo,
    ] {
        timeout(Duration::from_secs(30), exercise(swarm))
            .await
            .with_context(|| format!("tracker discovery timed out, swarm={swarm:?}"))??;
    }
    Ok(())
}
