//! The lab CA is confined to one client. The CLI and other jobs keep the default verifier.
use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_transfer_trust_is_local_to_the_client_and_checks_the_hostname() {
    let certs = tempfile::tempdir().unwrap();
    let mut server = Command::new("python3")
        .args(["-c", include_str!("../../../tests/fixtures/tls_origin.py")])
        .current_dir(certs.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the HTTPS fixture requires python3 and openssl");
    let mut port = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port.trim().parse::<u16>().unwrap()));
    let url = format!("https://{address}/fixture");
    let builder = || {
        crate::maglev_tls::client_builder()
            .no_proxy()
            .resolve("localhost", address)
            .timeout(Duration::from_secs(10))
    };
    let ca = reqwest::Certificate::from_pem(&std::fs::read(certs.path().join("ca.pem")).unwrap())
        .unwrap();
    let trusted = builder().tls_certs_merge([ca]).build().unwrap();

    // Check the very same CA and server key with a hostname absent from the certificate.
    let wrong = format!("https://localhost:{}/fixture", address.port());
    assert!(trusted.get(wrong).send().await.unwrap_err().is_connect());

    let files = tempfile::tempdir().unwrap();
    let d = Downloads::build(
        Handle::current(),
        None,
        files.path(),
        files.path(),
        None,
        vec![],
    );
    d.clients.lock().insert(
        (None, LanScope::for_host("127.0.0.1", false, &[]), true),
        Client::plain(trusted),
        16,
    );
    d.add(&url, r#"{"segments":1,"name":"fixture.bin"}"#)
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let row = &d.snapshots()[0];
            match row["state"].as_str().unwrap() {
                "finished" => break,
                "queued" | "resolving" | "downloading" | "verifying" => {}
                _ => panic!("unexpected transfer result: {row}"),
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("HTTPS transfer timed out");
    d.shutdown();
    assert_eq!(
        std::fs::read(files.path().join("fixture.bin")).unwrap(),
        (0..=255u8).cycle().take(4096).collect::<Vec<_>>()
    );

    // A second client in this process must still reject the private issuer.
    assert!(builder()
        .build()
        .unwrap()
        .get(&url)
        .send()
        .await
        .unwrap_err()
        .is_connect());
    drop(server.stdin.take());
    assert!(server.wait().unwrap().success());
}
