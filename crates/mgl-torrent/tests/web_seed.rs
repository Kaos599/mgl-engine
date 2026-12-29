//! A controlled BEP 19 origin. Only the low-level test session opts into
//! loopback HTTP. The public adapter must reject the very same torrent.
use anyhow::{Context, Result, ensure};
use mgl_torrent::{
    CancellationToken, Options, download_with_handle,
    librqbit::{AddTorrent, Session, SessionOptions, WebSeedState, maglev_tls},
};
use sha1w::{ISha1, Sha1};
use std::{fs, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::oneshot,
    time::{sleep, timeout},
};

const PIECE: usize = 32 * 1024;
const SIZE: usize = 12 * PIECE + 317;
const DEADLINE: Duration = Duration::from_secs(30);

fn payload() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

// A single file with a short final piece. No tracker, peer or other source.
fn metainfo(url: &str, bytes: &[u8]) -> Vec<u8> {
    let mut torrent = format!(
        "d4:infod6:lengthi{}e4:name11:payload.bin12:piece lengthi{PIECE}e6:pieces{}:",
        bytes.len(),
        bytes.len().div_ceil(PIECE) * 20
    )
    .into_bytes();
    for piece in bytes.chunks(PIECE) {
        let mut hash = Sha1::new();
        hash.update(piece);
        torrent.extend_from_slice(&hash.finish());
    }
    torrent.extend_from_slice(format!("e8:url-list{}:{url}e", url.len()).as_bytes());
    torrent
}

async fn serve(origin: TcpListener, bytes: Vec<u8>) -> Result<Vec<(usize, usize)>> {
    let mut ranges = Vec::new();
    let mut remaining = bytes.len();
    while remaining != 0 {
        let (socket, _) = origin.accept().await?;
        let mut conn = BufReader::new(socket);
        let mut line = String::new();
        conn.read_line(&mut line).await?;
        ensure!(
            line == "GET /payload.bin HTTP/1.1\r\n",
            "unexpected request: {line}"
        );
        let mut range = None;
        let mut fixture_client = false;
        loop {
            line.clear();
            ensure!(conn.read_line(&mut line).await? > 0, "short request");
            if line == "\r\n" {
                break;
            }
            let (key, value) = line.split_once(':').context("bad HTTP header")?;
            if key.eq_ignore_ascii_case("range") {
                let (a, b) = value
                    .trim()
                    .strip_prefix("bytes=")
                    .and_then(|s| s.split_once('-'))
                    .context("expected a closed byte range")?;
                range = Some((a.parse::<usize>()?, b.parse::<usize>()?));
            } else if key.eq_ignore_ascii_case("user-agent") {
                fixture_client = value.trim() == "mgl-web-seed-fixture";
            }
        }
        ensure!(fixture_client, "web seed ignored the supplied HTTP client");
        let (lo, hi) = range.context("missing Range header")?;
        ensure!(lo <= hi && hi < bytes.len(), "invalid Range header");
        let size = hi + 1 - lo;
        remaining = remaining.checked_sub(size).context("redundant range")?;
        ranges.push((lo, hi));
        let response = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {lo}-{hi}/{}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        conn.get_mut().write_all(response.as_bytes()).await?;
        conn.get_mut().write_all(&bytes[lo..=hi]).await?;
    }
    Ok(ranges)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bep19_web_seed_alone_completes_verified_pieces() -> Result<()> {
    let root = tempfile::tempdir()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}/payload.bin", listener.local_addr()?);
    let allowed = url.clone();
    let body = payload();
    let metadata = metainfo(&url, &body);
    let client = maglev_tls::client_builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("mgl-web-seed-fixture")
        .build()?;
    let session = Session::new_with_opts(
        root.path().to_owned(),
        SessionOptions {
            dht: None,
            listen: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            ipv4_only: true,
            web_seed_client: Some(client),
            web_seed_url_ok: Some(Arc::new(move |candidate| candidate == allowed)),
            ..Default::default()
        },
    )
    .await?;
    let handle = session
        .add_torrent(AddTorrent::from_bytes(metadata), None)
        .await?
        .into_handle()
        .context("missing torrent handle")?;
    let receive = async {
        handle.wait_until_completed().await?;
        // The web seed credits bytes after the piece completion notification.
        while !handle
            .web_seeds()
            .iter()
            .any(|w| w.downloaded_bytes == SIZE as u64)
        {
            sleep(Duration::from_millis(10)).await;
        }
        anyhow::Ok(())
    };
    let (mut ranges, ()) = timeout(DEADLINE, async {
        tokio::try_join!(serve(listener, body.clone()), receive)
    })
    .await
    .with_context(|| format!("web seed stalled: {:?}", handle.web_seeds()))??;
    let stats = handle.web_seeds();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].url, url);
    assert!(stats[0].last_error.is_none());
    assert!(handle.stats().finished);
    assert_eq!(handle.stats().progress_bytes, SIZE as u64);
    session.stop().await;
    ranges.sort_unstable();
    assert!(ranges.len() > 1);
    let mut next = 0;
    for (lo, hi) in ranges {
        assert_eq!(lo, next);
        next = hi + 1;
    }
    assert_eq!(next, SIZE);
    ensure!(
        fs::read(root.path().join("payload.bin"))? == body,
        "web seed payload differs"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_adapter_disables_loopback_seeds_without_connecting() -> Result<()> {
    rejected_loopback_seed("http").await?;
    rejected_loopback_seed("https").await
}

async fn rejected_loopback_seed(scheme: &str) -> Result<()> {
    let root = tempfile::tempdir()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("{scheme}://{}/payload.bin", listener.local_addr()?);
    let source = root.path().join("input.torrent");
    fs::write(&source, metainfo(&url, &payload()))?;
    let options = Options {
        disable_dht: true,
        disable_trackers: true,
        listen: Some(([127, 0, 0, 1], 0).into()),
        ..Default::default()
    };
    let stop = CancellationToken::new();
    let (tx, rx) = oneshot::channel();
    let output = root.path().join("receiver");
    let run = download_with_handle(
        source.to_str().unwrap(),
        &output,
        &options,
        |_| {},
        stop.clone(),
        move |handle| {
            let _ = tx.send(handle);
        },
    );
    let observe = async {
        let handle = rx.await.expect("transfer did not initialize");
        loop {
            let seeds = handle.web_seeds();
            assert_eq!(seeds.len(), 1);
            let seed = &seeds[0];
            assert_eq!(seed.url, url);
            if seed.state == WebSeedState::Disabled {
                assert_eq!(seed.downloaded_bytes, 0);
                assert_eq!(
                    seed.last_error.as_deref(),
                    Some("this address is not allowed")
                );
                stop.cancel();
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(DEADLINE, async {
        tokio::select! {
            biased;
            _ = listener.accept() => panic!("public adapter contacted a local web seed"),
            (result, ()) = async { tokio::join!(run, observe) } => assert_eq!(result.unwrap_err().to_string(), "cancelled"),
        }
    })
    .await?;
    Ok(())
}
