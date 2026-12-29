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
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let record = requests.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let record = record.clone();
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
                let _ = s.write_all(&vec![15; count]).await;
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
    let (url, _) = server(8192).await;
    let dir = tempfile::tempdir().unwrap();
    let r = Request {
        url,
        output: dir.path().join("bad"),
        sha256: Some("00".repeat(32)),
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
    discard(&r).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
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
