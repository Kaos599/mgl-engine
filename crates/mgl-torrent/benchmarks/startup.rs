//! Compare local-file adapter stages without network setup, piece I/O or peers.
//! This test lives outside normal builds and has no timing pass/fail threshold.
use super::*;
use std::{fs, hint::black_box, time::Instant};
use tokio::io::AsyncReadExt;

// Local file reader used in 05be8e4. Keep the same length and type checks.
async fn previous_read(path: &Path) -> Result<Bytes> {
    let max = web::MAX_EXACT_SOURCE_BYTES;
    ensure!(
        tokio::fs::symlink_metadata(path).await?.is_file(),
        "expected a regular metadata file"
    );
    let mut reader = tokio::fs::File::open(path).await?.take(max as u64 + 1);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await?;
    ensure!(bytes.len() <= max, "torrent metadata too large");
    Ok(bytes.into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "run on an idle machine with --release --ignored --nocapture"]
async fn local_file_stages() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("seed.torrent");
    let source = path.to_str().context("expected UTF-8 source")?;
    let mut rows = Vec::new();
    for pieces in [256, 65536] {
        // Only metadata is accessed. Both layouts represent 256 KiB pieces.
        let mut bytes = format!(
            "d4:infod6:lengthi{}e4:name7:payload12:piece lengthi262144e6:pieces{}:",
            pieces * 262144u64,
            pieces * 20
        )
        .into_bytes();
        bytes.resize(bytes.len() + pieces as usize * 20, b'a');
        bytes.extend_from_slice(b"ee");
        fs::write(&path, &bytes)?;
        // Warm both read paths and the runtime blocking pool before alternating.
        assert_eq!(previous_read(&path).await?, read_meta(&path).await?);
        for round in 0..12 {
            for previous in [round % 2 == 0, round % 2 != 0] {
                let root = temp.path().join(format!("{pieces}-{round}-{previous}"));
                let start = Instant::now();
                let _guard = storage::lock(&root)?;
                let locked = Instant::now();
                let raw = if previous {
                    previous_read(&path).await?
                } else {
                    read_meta(&path).await?
                };
                let read = Instant::now();
                let meta = torrent_from_bytes(&raw)?;
                black_box(meta.info_hash);
                // The old adapter decoded the input again inside inspect.
                let info = if previous {
                    torrent_from_bytes(&raw)?.info.data
                } else {
                    meta.info.data
                };
                let validated = storage::inspect(&root, info, None, false)?;
                let inspected = Instant::now();
                storage::save(&root, source, &raw)?;
                let saved = Instant::now();
                assert_eq!(u64::from(validated.lengths().total_pieces()), pieces);
                assert_eq!(
                    storage::load(&root.join(storage::CACHE), source)
                        .await?
                        .as_ref(),
                    &bytes
                );
                rows.push(serde_json::json!({
                    "pieces": pieces, "metadata_bytes": bytes.len(), "round": round, "previous": previous,
                    "lock_ns": (locked-start).as_nanos(), "read_ns": (read-locked).as_nanos(),
                    "parse_inspect_ns": (inspected-read).as_nanos(), "save_ns": (saved-inspected).as_nanos(),
                    "total_ns": (saved-start).as_nanos()
                }));
            }
        }
    }
    println!("STORAGE_STAGES {}", serde_json::to_string(&rows)?);
    Ok(())
}
