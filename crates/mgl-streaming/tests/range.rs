use mgl_streaming::StreamServer;
use mgl_torrent::librqbit::{CreateTorrentOptions, Session, SessionOptions};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{timeout, Duration},
};

#[tokio::test]
async fn serve_a_real_piece_range_and_release_listener() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let payload = root.path().join("clip.bin");
    let body: Vec<_> = (0..90_000).map(|i| (i % 239) as u8).collect();
    std::fs::write(&payload, &body)?;
    let session = Session::new_with_opts(
        root.path().to_path_buf(),
        SessionOptions {
            dht: None,
            listen: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            disable_web_seeds: true,
            ..Default::default()
        },
    )
    .await?;
    let (_, handle) = session
        .create_and_serve_torrent(
            &payload,
            CreateTorrentOptions {
                piece_length: Some(32768),
                ..Default::default()
            },
        )
        .await?;
    handle.wait_until_initialized().await?;
    let id = handle.info_hash();
    let server = StreamServer::for_torrent(handle).await?;
    let address = format!("127.0.0.1:{}", server.port);
    let url = server.url(&id, 0);
    let path = url.strip_prefix(&format!("http://{address}")).unwrap();
    let mut socket = TcpStream::connect(&address).await?;
    let request=format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nRange: bytes=32760-32780\r\nConnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    timeout(Duration::from_secs(10), socket.read_to_end(&mut response)).await??;
    assert!(response.starts_with(b"HTTP/1.1 206 Partial Content\r\n"));
    assert!(response.ends_with(&body[32760..=32780]));
    server.shutdown().await;
    assert!(TcpStream::connect(&address).await.is_err());
    session.stop().await;
    Ok(())
}
