//! Run the public adapter against a real TCP origin, including the publication
//! interval between a worker finishing and acknowledging its queue entry.
use mgl_http::{discard, download, Error, Request};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

async fn server(n: usize) -> (String, Arc<Mutex<Vec<String>>>) {
    changing_server(n, Arc::new(std::sync::atomic::AtomicU8::new(15))).await
}

async fn changing_server(
    n: usize,
    fill: Arc<std::sync::atomic::AtomicU8>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let record = requests.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let record = record.clone();
            let fill = fill.load(std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let mut end = 0;
                while !buf[..end].ends_with(b"\r\n\r\n") {
                    let Ok(got) = s.read(&mut buf[end..]).await else {
                        return;
                    };
                    if got == 0 {
                        return;
                    }
                    end += got;
                }
                let req = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let range = req.lines().find_map(|l| l.strip_prefix("range: bytes="));
                let (start, last) = range
                    .map(|r| {
                        let (a, b) = r.split_once('-').unwrap();
                        (a.parse().unwrap(), b.parse().unwrap_or(n - 1))
                    })
                    .unwrap_or((0usize, n - 1));
                let status = if range.is_some() {
                    format!("206 Partial Content\r\nContent-Range: bytes {start}-{last}/{n}")
                } else {
                    "200 OK".to_owned()
                };
                record.lock().unwrap().push(req);
                let count = last + 1 - start;
                let reply=format!("HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\nETag: \"first\"\r\nContent-Type: application/octet-stream\r\nContent-Length: {count}\r\nConnection: close\r\n\r\n");
                if s.write_all(reply.as_bytes()).await.is_err() {
                    return;
                }
                let _ = s.write_all(&vec![fill; count]).await;
            });
        }
    });
    (url, requests)
}

#[tokio::test]
async fn segmented_download_then_replay_commit() {
    let n = 9 * 1024 * 1024;
    let (url, requests) = server(n).await;
    let dir = tempfile::tempdir().unwrap();
    let data = vec![15; n];
    let r = Request {
        url,
        output: dir.path().join("artifact"),
        state_dir: Some(dir.path().join("queue")),
        segments: 3,
        headers: [("Authorization".into(), "Bearer secret".into())].into(),
        sha256: Some(format!("{:x}", Sha256::digest(&data))),
        ..Request::default()
    };
    assert!(!format!("{r:?}").contains("secret"));
    tokio::time::timeout(
        Duration::from_secs(30),
        download(r.clone(), CancellationToken::new(), |_| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(std::fs::read(&r.output).unwrap(), data);
    let before = requests.lock().unwrap().len();
    assert!(before >= 4);
    assert!(requests
        .lock()
        .unwrap()
        .iter()
        .all(|s| s.contains("authorization: bearer secret")));
    download(r.clone(), CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert_eq!(requests.lock().unwrap().len(), before);
    discard(&r).unwrap();
    assert!(matches!(
        download(r.clone(), CancellationToken::new(), |_| {}).await,
        Err(Error::Exists)
    ));
    assert_eq!(std::fs::read(&r.output).unwrap(), data);
}

#[tokio::test]
async fn cancelled_partial_reopens_and_uses_range() {
    let (url, requests) = server(4 * 1024 * 1024).await;
    let dir = tempfile::tempdir().unwrap();
    let mut r = Request {
        url,
        output: dir.path().join("large.bin"),
        limit_bps: 1024 * 1024,
        ..Request::default()
    };
    let stop = CancellationToken::new();
    let trigger = stop.clone();
    let first = tokio::time::timeout(
        Duration::from_secs(15),
        download(r.clone(), stop, move |p| {
            if p.downloaded > 0 {
                trigger.cancel()
            }
        }),
    )
    .await
    .unwrap();
    assert!(matches!(first, Err(Error::Cancelled)), "{first:?}");
    assert!(!r.output.exists());
    r.limit_bps = 0;
    requests.lock().unwrap().clear();
    // Another queue can target the same output without owning this part.
    let other = Request {
        state_dir: Some(dir.path().join("other")),
        ..r.clone()
    };
    std::fs::create_dir(other.state_dir.as_ref().unwrap()).unwrap();
    discard(&other).unwrap();
    tokio::time::timeout(
        Duration::from_secs(15),
        download(r.clone(), CancellationToken::new(), |_| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(std::fs::read(&r.output).unwrap(), vec![15; 4 * 1024 * 1024]);
    assert!(requests
        .lock()
        .unwrap()
        .iter()
        .any(|r| r.contains("range: bytes=") && !r.contains("range: bytes=0-")));
}

#[tokio::test]
async fn failed_digest_never_published() {
    let fill = Arc::new(std::sync::atomic::AtomicU8::new(15));
    let (url, seen) = changing_server(8192, fill.clone()).await;
    let correct = vec![31; 8192];
    let dir = tempfile::tempdir().unwrap();
    let r = Request {
        url,
        output: dir.path().join("bad"),
        sha256: Some(format!("{:x}", Sha256::digest(&correct))),
        ..Request::default()
    };
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        download(r.clone(), CancellationToken::new(), |_| {}),
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Checksum)), "{result:?}");
    assert!(!r.output.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let before = seen.lock().unwrap().len();
    fill.store(31, std::sync::atomic::Ordering::SeqCst);
    download(r.clone(), CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert!(seen.lock().unwrap().len() > before);
    assert_eq!(std::fs::read(&r.output).unwrap(), correct);
}

#[tokio::test]
async fn invalid_header_and_stop_create_no_state() {
    let dir = tempfile::tempdir().unwrap();
    let r = Request {
        url: "http://localhost/".into(),
        output: dir.path().join("bad"),
        headers: [("Range".into(), "bytes=7-".into())].into(),
        ..Request::default()
    };
    assert!(matches!(
        download(r.clone(), CancellationToken::new(), |_| {}).await,
        Err(Error::Invalid)
    ));
    let stop = CancellationToken::new();
    stop.cancel();
    assert!(matches!(
        download(r, stop, |_| {}).await,
        Err(Error::Cancelled)
    ));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn original_origin_credentials_never_follow_redirect_to_another_port() {
    let (url, seen) = server(8192).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}/redirect", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0; 4096];
            let mut end = 0;
            while !buf[..end].ends_with(b"\r\n\r\n") {
                let n = s.read(&mut buf[end..]).await.unwrap();
                if n == 0 {
                    return;
                }
                end += n;
            }
            let reply=format!("HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = s.write_all(reply.as_bytes()).await;
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let r = Request {
        url: origin,
        output: dir.path().join("redirect.bin"),
        headers: [
            ("Authorization".into(), "Bearer hidden".into()),
            ("Cookie".into(), "session=hidden".into()),
            ("X-Test-Private".into(), "hidden".into()),
        ]
        .into(),
        ..Request::default()
    };
    tokio::time::timeout(
        Duration::from_secs(30),
        download(r, CancellationToken::new(), |_| {}),
    )
    .await
    .unwrap()
    .unwrap();
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|s| !s.contains("hidden")));
}

#[tokio::test]
async fn live_writer_rejects_competing_writer_and_corrupt_restore_stays_intact() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let r = Request {
        url: format!("http://{}/waiting", listener.local_addr().unwrap()),
        output: dir.path().join("waiting"),
        ..Request::default()
    };
    let stop = CancellationToken::new();
    let t = tokio::spawn(download(r.clone(), stop.clone(), |_| {}));
    let _incoming = tokio::time::timeout(Duration::from_secs(20), listener.accept())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(discard(&r), Err(Error::Busy)));
    assert!(matches!(
        download(r.clone(), CancellationToken::new(), |_| {}).await,
        Err(Error::Busy)
    ));
    stop.cancel();
    assert!(matches!(t.await.unwrap(), Err(Error::Cancelled)));
    let store = std::fs::read_dir(dir.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("maglev-downloads.json");
    assert!(store.is_file());
    std::fs::write(&store, b"{bad").unwrap();
    assert!(matches!(
        download(r.clone(), CancellationToken::new(), |_| {}).await,
        Err(Error::InvalidState)
    ));
    assert_eq!(std::fs::read(&store).unwrap(), b"{bad");
    discard(&r).unwrap();
}

#[cfg(all(target_os = "android", not(feature = "android-boost")))]
#[test]
fn routing_requires_the_explicit_android_adapter() {
    mgl_http::boost::set_network(123);
    assert!(!mgl_http::boost::network_on());
    assert_eq!(mgl_http::boost::current_handle(), 0);
}
