//! Exercise the standalone binary against a real loopback seed, including
//! a second process recovering the submitted job and verifying it offline.
use mgl_engine::torrent::librqbit::{
    CreateTorrentOptions, ListenerMode, ListenerOptions, Session, SessionOptions,
};
use std::{fs, path::Path, time::Duration};
use tokio::{process::Command, time::timeout};

async fn run(root: &Path, args: &[&str]) -> serde_json::Value {
    run_with_server(root, args, "").await
}
async fn run_with_server(root: &Path, args: &[&str], server: &str) -> serde_json::Value {
    let result = timeout(
        Duration::from_secs(60),
        Command::new(env!("CARGO_BIN_EXE_maglev"))
            .env("MGL_TORZNAB_LAB_URL", server)
            .env("MGL_TORZNAB_LAB_KEY", "sample + key")
            .kill_on_drop(true)
            .current_dir(root)
            .args(["--state-dir", "queue", "--json"])
            .args(args)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(result.status.success(), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn submit_magnet_run_and_verify_in_separate_processes() {
    transfer(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torznab_search_select_transfer_and_verify_in_separate_processes() {
    transfer(true).await;
}

async fn transfer(search: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let input = root.join("payload.bin");
    let data: Vec<_> = (0..393_311).map(|x| (x % 251) as u8).collect();
    fs::write(&input, &data).unwrap();
    let session = Session::new_with_opts(
        root.to_owned(),
        SessionOptions {
            dht: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            disable_web_seeds: true,
            ipv4_only: true,
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: "127.0.0.1:0".parse().unwrap(),
                ipv4_only: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (created, seed) = session
        .create_and_serve_torrent(
            &input,
            CreateTorrentOptions {
                piece_length: Some(32 * 1024),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    seed.wait_until_initialized().await.unwrap();
    let magnet = created.as_magnet().to_string();
    let peer = session.listen_addr().unwrap().to_string();
    let mut endpoint = String::new();
    let mut task = None;
    let selection;
    let mut args = if search {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        endpoint = format!("http://{}/index", listener.local_addr().unwrap());
        let hash = created.info_hash().as_string();
        let response = format!(
            "<rss><channel><item><title>Sample data</title><type>public</type><torznab:attr name='infohash' value='{hash}'/><torznab:attr name='seeders' value='1'/></item></channel></rss>"
        );
        task = Some(tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut socket).lines();
                let first = lines.next_line().await.unwrap().unwrap();
                assert!(first.starts_with("GET /index/api?t=search&q=sample%20%26%20data&apikey=sample%20%2B%20key&cat=4000&limit=50&offset=0 "));
                while !lines.next_line().await.unwrap().unwrap().is_empty() {}
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/rss+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
            }
        }));
        let mut args = vec![
            "search",
            "sample & data",
            "--indexer",
            "lab",
            "--category",
            "apps",
        ];
        let found = run_with_server(root, &args, &endpoint).await;
        assert_eq!(found["results"][0]["id"], hash);
        assert!(!found.to_string().contains("sample + key"));
        assert!(!found.to_string().contains("magnet:"));
        selection = found["results"][0]["selection"]
            .as_str()
            .unwrap()
            .to_owned();
        args.extend(["--select", &selection]);
        args
    } else {
        vec!["add", magnet.as_str()]
    };
    args.extend([
        "--output",
        "result",
        "--no-dht",
        "--no-trackers",
        "--no-web-seeds",
        "--peer",
        &peer,
        "--listen",
        "127.0.0.1:0",
        "--enqueue",
    ]);
    let added = run_with_server(root, &args, &endpoint).await;
    if let Some(task) = task {
        task.await.unwrap();
    }
    assert_eq!(added["state"], "queued");
    assert_eq!(run(root, &["run"]).await["complete"], 1);
    session.stop().await;
    assert_eq!(fs::read(root.join("result/payload.bin")).unwrap(), data);
    assert_eq!(run(root, &["verify", "1"]).await["verified"], 1);
}

#[tokio::test]
async fn seed_limits_require_opt_in_and_a_finite_ratio() {
    let dir = tempfile::tempdir().unwrap();
    let hash = "0123456789012345678901234567890123456789";
    for flags in [
        &["--seed-ratio-limit", "1.5"][..],
        &["--seed-time-limit-mins", "10"],
        &["--seed", "--seed-ratio-limit", "NaN"],
        &["--seed", "--seed-ratio-limit=-0.5"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_maglev"))
            .current_dir(dir.path())
            .args(["--state-dir", "queue", "--json", "add", hash, "--enqueue"])
            .args(flags)
            .output()
            .await
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
    }
    let added = run(
        dir.path(),
        &[
            "add",
            hash,
            "--enqueue",
            "--seed",
            "--seed-ratio-limit",
            "1.5",
            "--seed-time-limit-mins",
            "10",
        ],
    )
    .await;
    assert_eq!(added["state"], "queued");
}
