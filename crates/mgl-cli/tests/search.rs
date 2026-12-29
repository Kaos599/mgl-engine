//! CLI search behavior against controlled indexers. No live network.
use serde_json::Value;
use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command,
    time::timeout,
};

async fn run(root: &Path, server: &str, args: &[&str], exit: i32) -> Value {
    let output = timeout(
        Duration::from_secs(35),
        Command::new(env!("CARGO_BIN_EXE_maglev"))
            .kill_on_drop(true)
            .current_dir(root)
            .env("MGL_TORZNAB_HOME_URL", server)
            .env("MGL_TORZNAB_HOME_KEY", "test-only-key")
            .args(["--state-dir", "queue", "--json"])
            .args(args)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    for text in [&output.stdout, &output.stderr] {
        let s = String::from_utf8_lossy(text);
        assert!(!s.contains("test-only-key") && !s.contains("signed-token"));
    }
    serde_json::from_slice(&output.stdout).unwrap()
}

async fn serve(responder: impl Fn(&str) -> (u16, String) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            let first = lines.next_line().await.unwrap().unwrap();
            while !lines.next_line().await.unwrap().unwrap().is_empty() {}
            let (code, body) = responder(first.split_whitespace().nth(1).unwrap());
            let mut response = format!(
                "HTTP/1.1 {code} Status\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            if !first.starts_with("HEAD ") {
                response += &body
            }
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn opds_select_direct_file_download_and_verify() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let base = serve(|path| match path {
        "/ebooks/search.opds/?query=A%20book" => (
            200,
            "<feed><entry><id>/ebooks/42.opds</id><title>A book</title></entry></feed>".into(),
        ),
        "/ebooks/42.epub3.images" => (200, "synthetic book".into()),
        _ => (404, "".into()),
    })
    .await;
    let mirror = format!("gutenberg={base}");
    let mut args = vec![
        "search",
        "A book",
        "--indexer",
        &mirror,
        "--category",
        "books",
    ];
    let list = run(root, "", &args, 0).await;
    let item = &list["results"][0];
    assert_eq!(item["id"], "gutenberg:42");
    assert_eq!(item["direct"], true);
    args.extend([
        "--select",
        item["selection"].as_str().unwrap(),
        "-o",
        "book.epub",
    ]);
    let job = run(root, "", &args, 0).await;
    assert_eq!(job["state"], "complete");
    assert_eq!(
        std::fs::read(root.join("book.epub")).unwrap(),
        b"synthetic book"
    );
    assert_eq!(run(root, "", &["verify", "1"], 0).await["verified"], 1);
}

#[tokio::test]
async fn changed_privacy_cannot_select_a_public_duplicate() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let hash = "a".repeat(40);
    let home=serve(move |path|{
        if path.starts_with("/api?"){
            (200,format!("<rss><channel><item><title>Restricted</title><type>private</type><link><![CDATA[magnet:?xt=urn:btih:{hash}&tr=https://example.org/signed-token]]></link><torznab:attr name='seeders' value='0'/></item></channel></rss>"))
        }else{
            (200,format!(r#"{{"response":{{"docs":[{{"btih":"{hash}","identifier":"demo","title":"Public"}}]}}}}"#))
        }
    }).await;
    let mirror = format!("archive={home}");
    let list = run(
        root,
        &home,
        &[
            "search",
            "sample",
            "--indexer",
            &mirror,
            "--indexer",
            "home",
            "--include-dead",
        ],
        0,
    )
    .await;
    let hit = &list["results"][0];
    assert_eq!(hit["policy"], "private");
    assert_eq!(hit["sources"].as_array().unwrap().len(), 2);
    let mut args = vec![
        "search",
        "sample",
        "--indexer",
        &mirror,
        "--select",
        hit["selection"].as_str().unwrap(),
        "--enqueue",
    ];
    run(root, &home, &args, 3).await;
    assert_eq!(run(root, &home, &["list"], 0).await, serde_json::json!([]));
    args.extend(["--indexer", "home", "--include-dead"]);
    let job = run(root, &home, &args, 0).await;
    assert_eq!(job["state"], "queued");
    let db = std::fs::read(root.join("queue/queue.sqlite3")).unwrap();
    let db = String::from_utf8_lossy(&db);
    assert!(!db.contains("test-only-key"));
    assert!(db.contains("x.maglev.private=1"));
}

#[tokio::test]
async fn offline_invalid_and_failed_indexers_are_explicit() {
    let tmp = tempfile::tempdir().unwrap();
    let base = serve(|_| (200, "<error description='test-only-key'/>".into())).await;
    let args = ["search", "linux", "--indexer", "home"];
    let report = run(tmp.path(), &base, &args, 1).await;
    assert_eq!(report["sources"][0]["error"], "indexer");
    run(
        tmp.path(),
        &base,
        &[
            "search",
            "linux",
            "--indexer",
            "home",
            "--min-size",
            "99",
            "--max-size",
            "1",
        ],
        2,
    )
    .await;
    run(tmp.path(), &base, &["config", "--offline", "true"], 0).await;
    run(tmp.path(), &base, &args, 4).await;
}
