//! Exercise Maglev as a script would. Each request is a fresh process. Only
//! --json output, documented flags and the shared state directory connect them.
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command,
    time::timeout,
};

const SIGNED_PATH: &str = "/sample.bin?signature=private-test-signature";
const BOOK: &str = "Local test edition";

async fn invoke(dir: &Path, args: &[&str], code: i32) -> Value {
    let output = timeout(
        Duration::from_secs(30),
        Command::new(env!("CARGO_BIN_EXE_maglev"))
            .current_dir(dir)
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost")
            .args(["--state-dir", "state", "--json"])
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI timed out")
    .expect("launch maglev");
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains("private-test-signature"));
        assert!(!text.contains("?signature="));
    }
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("expected exactly one JSON value")
}

#[tokio::test]
async fn describe_errors_and_local_classification() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let spec = invoke(root, &["describe"], 0).await;
    assert_eq!(spec["name"], "maglev");
    assert_eq!(spec["schema"], 1);
    assert_eq!(spec["exit_codes"]["2"], "invalid input");
    let search = spec["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "search")
        .unwrap();
    assert_eq!(search["interactive"], false);
    let flags = search["arguments"].as_array().unwrap();
    assert!(
        flags
            .iter()
            .any(|f| f["flag"] == "--select" && f["value"] == true)
    );
    assert!(
        flags
            .iter()
            .any(|f| f["flag"] == "--enqueue" && f["value"] == false)
    );

    // Keep a listening socket open to catch any unexpected network access.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{SIGNED_PATH}", listener.local_addr().unwrap());
    let bad = invoke(root, &["download", &url, "--malformed-flag"], 2).await;
    assert_eq!(bad["error"], "invalid_input");
    let found = invoke(
        root,
        &["sniff", &url, "--mime", "application/vnd.apple.mpegurl"],
        0,
    )
    .await;
    assert_eq!(found["kind"], "Video");
    assert_eq!(found["extension"], "m3u8");
    assert_eq!(found["stream"], "HLS");
    assert!(
        timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn patch_persist_and_restore_settings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let before = invoke(root, &["config"], 0).await;
    invoke(
        root,
        &["config", "--parallelism", "3", "--offline", "true"],
        0,
    )
    .await;
    let updated = invoke(
        root,
        &["config", "--download-bps", "8192", "--upload-bps", "2048"],
        0,
    )
    .await;
    assert_eq!(updated["parallelism"], 3);
    assert_eq!(updated["offline"], true);
    assert_eq!(updated["download_bps"], 8192);
    assert_eq!(updated["upload_bps"], 2048);
    assert_eq!(invoke(root, &["config"], 0).await, updated);
    invoke(
        root,
        &[
            "config",
            "--parallelism",
            &before["parallelism"].to_string(),
            "--offline",
            &before["offline"].to_string(),
            "--download-bps",
            &before["download_bps"].to_string(),
            "--upload-bps",
            &before["upload_bps"].to_string(),
        ],
        0,
    )
    .await;
    assert_eq!(invoke(root, &["config"], 0).await, before);
}

async fn catalogue() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            let Some(request) = lines.next_line().await.unwrap() else {
                continue;
            };
            while let Ok(Some(header)) = lines.next_line().await {
                if header.is_empty() {
                    break;
                }
            }
            let (code, data) = match request.split_whitespace().nth(1).unwrap() {
                "/ebooks/search.opds/?query=Rail%20guide" => (
                    200,
                    concat!(
                        "<feed><entry><id>/ebooks/41.opds</id><title>Rail guide A</title></entry>",
                        "<entry><id>/ebooks/42.opds</id><title>Rail guide B</title></entry></feed>"
                    ),
                ),
                "/ebooks/41.epub3.images" => (200, "Wrong edition"),
                "/ebooks/42.epub3.images" => (200, BOOK),
                SIGNED_PATH => (200, "signed fixture"),
                _ => (404, ""),
            };
            let mut response = format!(
                "HTTP/1.1 {code} Status\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                data.len()
            );
            if !request.starts_with("HEAD ") {
                response.push_str(data);
            }
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn select_exact_match_then_control_and_verify_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirror = format!("gutenberg={}", catalogue().await);
    let mut search = vec![
        "search",
        "Rail guide",
        "--indexer",
        &mirror,
        "--sort",
        "name",
    ];
    let report = invoke(root, &search, 0).await;
    let selected = &report["results"][1];
    assert_eq!(selected["id"], "gutenberg:42");
    let token = selected["selection"].as_str().unwrap();
    search.extend(["--enqueue", "--output", "edition.epub", "--select", "stale"]);
    assert_eq!(invoke(root, &search, 3).await["error"], "missing");
    assert_eq!(invoke(root, &["list"], 0).await, json!([]));
    *search.last_mut().unwrap() = token;
    let job = invoke(root, &search, 0).await;
    assert_eq!(job["state"], "queued");
    let id = job["id"].to_string();
    assert_eq!(invoke(root, &["status", &id], 0).await, job);
    assert_eq!(invoke(root, &["pause", &id], 0).await["state"], "paused");
    assert_eq!(invoke(root, &["run"], 0).await["complete"], 0);
    let resumed = invoke(root, &["resume", &id, "--enqueue"], 0).await;
    assert_eq!(resumed["state"], "queued");
    let output = root.join("edition.epub");
    assert!(!output.exists());
    let run = invoke(root, &["run"], 0).await;
    assert_eq!(run["complete"], 1);
    assert_eq!(run["downloaded"], BOOK.len());
    assert_eq!(fs::read_to_string(&output).unwrap(), BOOK);
    assert_eq!(invoke(root, &["status", &id], 0).await["state"], "complete");
    assert_eq!(
        invoke(root, &["verify", &id], 0).await["verified"],
        job["id"]
    );
    assert_eq!(invoke(root, &["stats"], 0).await, run);
    assert_eq!(
        invoke(root, &["remove", &id], 0).await["removed"],
        job["id"]
    );
    assert_eq!(invoke(root, &["status", &id], 3).await["error"], "missing");
    assert_eq!(invoke(root, &["stats"], 0).await["jobs"], 0);
    assert_eq!(fs::read_to_string(output).unwrap(), BOOK);
}

#[tokio::test]
async fn signed_query_reaches_the_server_but_neither_output_stream() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let url = format!("{}{SIGNED_PATH}", catalogue().await);
    let queued = invoke(root, &["download", &url, "--enqueue"], 0).await;
    assert_eq!(invoke(root, &["list"], 0).await[0], queued);
    assert_eq!(invoke(root, &["run"], 0).await["complete"], 1);
    let id = queued["id"].to_string();
    assert_eq!(invoke(root, &["status", &id], 0).await["state"], "complete");
    assert_eq!(
        fs::read_to_string(root.join("sample.bin")).unwrap(),
        "signed fixture"
    );
}

#[tokio::test]
async fn unattended_discovery_and_usage_errors_never_enter_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let spec = invoke(root, &["describe"], 0).await;
    for command in spec["commands"].as_array().unwrap() {
        assert!(command["description"].is_string(), "{command}");
        assert_eq!(command["interactive"], command["name"] == "tui");
    }
    for args in [
        &["tui"][..],
        &[],
        &["unknown"],
        &["download"],
        &["status", "NaN"],
    ] {
        let error = invoke(root, args, 2).await;
        assert_eq!(error["error"], "invalid_input");
    }
    assert!(!root.join("state").exists());
    let missing = invoke(root, &["status", "991"], 3).await;
    assert!(missing["error"].is_string());
    assert_eq!(invoke(root, &["transfers"], 0).await, json!([]));
    assert_eq!(
        invoke(root, &["settings"], 0).await,
        invoke(root, &["config"], 0).await
    );
}

#[tokio::test]
async fn discover_aliases_and_disable_terminal_search_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let spec = invoke(root, &["describe"], 0).await;
    let commands = spec["commands"].as_array().unwrap();
    let command = |name| commands.iter().find(|c| c["name"] == name).unwrap();
    for (name, alias) in [("tui", "ui"), ("list", "transfers"), ("config", "settings")] {
        assert_eq!(command(name)["aliases"], json!([alias]));
    }
    assert!(
        command("download")["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["flag"] == "--header" && a["short"] == "-H" && a["repeatable"] == true)
    );
    assert!(
        command("preferences")["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["flag"] == "--clear-indexers" && a["value"] == false)
    );
    let original = invoke(root, &["preferences"], 0).await;
    let empty = invoke(
        root,
        &["preferences", "--clear-indexers", "--motion", "false"],
        0,
    )
    .await;
    assert_eq!(empty["indexers"], json!([]));
    assert_eq!(empty["motion"], false);
    invoke(
        root,
        &["preferences", "--clear-indexers", "--indexer", "archive"],
        2,
    )
    .await;
    assert_eq!(invoke(root, &["preferences"], 0).await, empty);
    assert_eq!(invoke(root, &["preferences", "--reset"], 0).await, original);
}

#[test]
fn closed_output_pipe_does_not_panic() {
    for (args, code) in [
        (&["--json", "describe"][..], 1),
        (&["describe"][..], 1),
        (&["--json", "tui"][..], 2),
        (&["--json", "unknown"][..], 2),
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_maglev"))
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn unattended_terminal_can_report_usage_with_closed_stderr() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_maglev"))
        .arg("tui")
        .stderr(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}
