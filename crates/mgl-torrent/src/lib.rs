//! Maglev's BitTorrent v1 downloader. One managed transfer per output directory.
//! Call [download] again to resume. The metadata is saved and every existing
//! piece is checked before being trusted. Use [verify] to check without network I/O.
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
/// Low-level protocol controls, including piece-aware async file streams.
pub use librqbit;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerOptions,
    ManagedTorrent, Session, SessionOptions,
    limits::{CHUNK_MAX, LimitsConfig},
    torrent_from_bytes,
};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, num::NonZeroU32, path::Path, sync::Arc, time::Duration};
use tokio::time::timeout;
pub use tokio_util::sync::CancellationToken;

mod guarded;
mod seeding;
pub mod source;
#[cfg(test)]
#[path = "../benchmarks/startup.rs"]
mod startup;
mod storage;
mod web;

/// Settings applied to discovery and transfer. Private discovery uses the
/// supplied tracker only. Limits below a 16 KiB protocol chunk are rounded up.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Bytes per second. Zero disables throttling.
    pub download_bps: u32,
    /// Bytes per second. Zero disables throttling.
    pub upload_bps: u32,
    /// Select zero-based file indices, or all files when absent.
    pub only_files: Option<Vec<usize>>,
    /// File indices to request first, in descending priority.
    pub priority: Vec<usize>,
    /// Prefer pieces in file order. Streaming reads can override this.
    pub sequential: bool,
    /// Keep uploading after completion until cancelled or either seed limit is reached.
    pub seed: bool,
    /// Stop once session uploads divided by verified selected bytes reach this ratio.
    /// Requires seeding. Zero disables this limit.
    pub seed_ratio_limit: f64,
    /// Stop after this many active seeding minutes in the current transfer invocation.
    /// Requires seeding. Zero disables this limit.
    pub seed_time_limit_mins: u32,
    pub private: bool,
    pub disable_dht: bool,
    pub disable_trackers: bool,
    pub disable_web_seeds: bool,
    pub initial_peers: Vec<SocketAddr>,
    pub peer_limit: Option<usize>,
    /// Override the default ephemeral port for incoming peer connections.
    pub listen: Option<SocketAddr>,
    pub trackers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Verified bytes in selected pieces, including data present on restart.
    pub downloaded: u64,
    pub total: u64,
    /// Uploads since the start of this session.
    pub uploaded: u64,
}

fn limit(rate: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(rate).map(|r| r.max(NonZeroU32::new(CHUNK_MAX).unwrap()))
}

async fn read_meta(path: &Path) -> Result<Bytes> {
    read_bounded(path, web::MAX_EXACT_SOURCE_BYTES).await
}

async fn read_bounded(path: &Path, max: usize) -> Result<Bytes> {
    // Metadata is small and local. Dispatch once for the entire bounded read.
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let metadata = std::fs::symlink_metadata(&path)?;
        ensure!(metadata.is_file(), "expected a regular metadata file");
        let mut reader = std::fs::File::open(path)?.take(max as u64 + 1);
        // File size is only a hint. Always check the bytes actually read.
        let mut bytes = Vec::with_capacity(metadata.len().min(max as u64) as usize + 1);
        reader.read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= max, "torrent metadata too large");
        Ok(bytes.into())
    })
    .await?
}

fn parse(raw: &str) -> Result<source::Source> {
    if raw.starts_with(source::PRIVATE_PREFIX) {
        return source::parse_source(raw);
    }
    if !raw.contains("://")
        && !raw.to_ascii_lowercase().starts_with("magnet:")
        && !(raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        ensure!(!raw.is_empty(), "missing source");
        return Ok(source::Source::File(raw.into()));
    }
    source::parse_source(raw)
}

fn settings(src: &source::Source, opts: &Options) -> Result<AddTorrentOptions> {
    let private = opts.private
        || match src {
            source::Source::Magnet(m) => m.discovery == source::Discovery::Private,
            source::Source::PrivateMetainfo(_) => true,
            source::Source::Url(u) => source::restricted_magnet(u),
            _ => false,
        };
    ensure!(opts.peer_limit != Some(0), "peer limit must be positive");
    Ok(AddTorrentOptions {
        private_discovery: private,
        only_files: opts.only_files.clone(),
        initial_peers: (!private).then(|| opts.initial_peers.clone()),
        trackers: (!private).then(|| opts.trackers.clone()),
        peer_limit: opts.peer_limit,
        sequential: opts.sequential,
        disable_trackers: opts.disable_trackers,
        disable_web_seeds: opts.disable_web_seeds || private,
        ratelimits: LimitsConfig {
            download_bps: limit(opts.download_bps),
            upload_bps: limit(opts.upload_bps),
        },
        ..Default::default()
    })
}

// Discovery reads trackers from the URI only. Reconstruct it using the
// already validated hash and the trackers allowed by the privacy policy.
fn discovery_uri(m: &source::MagnetInfo, opts: &AddTorrentOptions) -> Result<String> {
    let mut magnet = url::Url::parse(&format!("magnet:?xt=urn:btih:{}", m.info_hash))?;
    for tracker in m.trackers.iter().chain(opts.trackers.iter().flatten()) {
        magnet.query_pairs_mut().append_pair("tr", tracker);
    }
    Ok(magnet.to_string())
}

async fn resolve(
    session: &Arc<Session>,
    src: &source::Source,
    opts: &mut AddTorrentOptions,
) -> Result<Bytes> {
    match src {
        source::Source::PrivateMetainfo(data) => Ok(data.0.clone()),
        source::Source::File(p) => read_meta(Path::new(p)).await,
        source::Source::Url(url) => web::fetch_exact_source(url)
            .await
            .map_err(|_| anyhow::anyhow!("could not read public HTTPS torrent")),
        source::Source::Magnet(m) => {
            if !opts.private_discovery {
                let exact = async {
                    for url in &m.exact_sources {
                        if let Ok(bytes) = web::fetch_exact_source(url).await
                            && torrent_from_bytes(&bytes)
                                .is_ok_and(|meta| meta.info_hash.as_string() == m.info_hash)
                        {
                            return Some(bytes);
                        }
                    }
                    None
                };
                if let Ok(Some(bytes)) = timeout(web::EXACT_SOURCE_TIMEOUT, exact).await {
                    return Ok(bytes);
                }
            }
            let magnet = discovery_uri(m, opts)?;
            let lookup = AddTorrentOptions {
                list_only: true,
                private_discovery: opts.private_discovery,
                initial_peers: opts.initial_peers.clone(),
                ..Default::default()
            };
            let result = timeout(
                Duration::from_secs(120),
                session.add_torrent(AddTorrent::from_url(magnet), Some(lookup)),
            )
            .await
            .context("magnet metadata timeout")??;
            let AddTorrentResponse::ListOnly(list) = result else {
                bail!("expected magnet metadata")
            };
            if !opts.private_discovery {
                opts.initial_peers
                    .get_or_insert_default()
                    .extend(list.seen_peers);
            }
            Ok(list.torrent_bytes)
        }
    }
}

/// Download or resume in a dedicated directory. Cancel via the token and
/// await shutdown before opening the same directory again.
pub async fn download(
    source: &str,
    output: &Path,
    options: &Options,
    progress: impl Fn(Progress) + Send + Sync,
    cancel: CancellationToken,
) -> Result<()> {
    download_with_handle(source, output, options, progress, cancel, |_| {}).await
}

/// Like [download], with access to the initialized handle for live controls,
/// diagnostics and [ManagedTorrent::stream]. The handle expires on shutdown.
pub async fn download_with_handle(
    source: &str,
    output: &Path,
    options: &Options,
    progress: impl Fn(Progress) + Send + Sync,
    cancel: CancellationToken,
    ready: impl FnOnce(Arc<ManagedTorrent>) + Send,
) -> Result<()> {
    transfer(
        source,
        output,
        options,
        progress,
        cancel,
        ready,
        guarded::Output::new,
    )
    .await
}

async fn transfer(
    source: &str,
    output: &Path,
    options: &Options,
    progress: impl Fn(Progress) + Send + Sync,
    cancel: CancellationToken,
    ready: impl FnOnce(Arc<ManagedTorrent>) + Send,
    protect: impl FnOnce(std::fs::File) -> guarded::Output + Send,
) -> Result<()> {
    let src = parse(source)?;
    options.validate_seed_limits()?;
    let mut opts = settings(&src, options)?;
    ensure!(!cancel.is_cancelled(), "cancelled");
    let ownership = protect(storage::lock(output)?);
    opts.storage_factory = Some(ownership.factory());
    let token = CancellationToken::new();
    let _guard = token.clone().drop_guard();
    let session = Session::new_with_opts(
        output.to_owned(),
        SessionOptions {
            cancellation_token: Some(token),
            dht: (!options.disable_dht && !opts.private_discovery).then(|| DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            disable_trackers: options.disable_trackers,
            disable_web_seeds: opts.disable_web_seeds,
            web_seed_client: (!opts.disable_web_seeds)
                .then(|| web::public_https_client(None))
                .transpose()
                .map_err(anyhow::Error::msg)?,
            web_seed_url_ok: Some(Arc::new(source::is_fetchable_https)),
            disable_local_service_discovery: true,
            ipv4_only: options.listen.is_some_and(|addr| addr.is_ipv4()),
            listen: Some(ListenerOptions {
                ipv4_only: options.listen.is_some_and(|addr| addr.is_ipv4()),
                listen_addr: options
                    .listen
                    .unwrap_or_else(|| ListenerOptions::default().listen_addr),
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await?;
    let run = async {
        let cache = output.join(storage::CACHE);
        let resume = cache.try_exists()?;
        let bytes = if resume {
            storage::load(&cache, source).await?
        } else {
            resolve(&session, &src, &mut opts).await?
        };
        let meta = torrent_from_bytes(&bytes)?;
        match &src {
            source::Source::Magnet(m) => {
                ensure!(
                    meta.info_hash.as_string() == m.info_hash,
                    "magnet hash mismatch"
                );
                if !opts.private_discovery {
                    opts.trackers
                        .get_or_insert_default()
                        .extend(m.trackers.clone());
                }
                opts.web_seeds = Some(web::web_seeds_for(&m.web_seeds, &meta.url_list));
                opts.replace_web_seeds = true;
            }
            source::Source::File(p) if resume && Path::new(p).try_exists()? => ensure!(
                torrent_from_bytes(&read_meta(Path::new(p)).await?)?.info_hash == meta.info_hash,
                "torrent source changed"
            ),
            _ => (),
        }
        let info = storage::inspect(output, meta.info.data, opts.only_files.as_deref(), resume)?;
        if info.info().private {
            opts.initial_peers = None;
            opts.trackers = None;
        }
        if !resume {
            ensure!(
                bytes.len() <= web::MAX_EXACT_SOURCE_BYTES,
                "torrent metadata too large"
            );
            storage::save(output, source, &bytes)?;
        }
        opts.output_folder = Some(
            output
                .to_str()
                .context("torrent directory must be UTF-8")?
                .to_owned(),
        );
        opts.restore_hash = Some(meta.info_hash);
        opts.overwrite = resume;
        let torrent = session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await?
            .into_handle()
            .context("no torrent handle")?;
        if !options.priority.is_empty() {
            torrent.set_file_priority_order(options.priority.clone());
        }
        torrent.set_maglev_no_seed(!options.seed);
        torrent.wait_until_initialized().await?;
        ready(torrent.clone());
        let mut accounting = seeding::Accounting::default();
        loop {
            let state = torrent.stats();
            ensure!(state.error.is_none(), "torrent transfer failed");
            let (uploaded, stop) = accounting.observe(options, &state, std::time::Instant::now());
            if stop && options.seed {
                // Refuse further chunk uploads before callbacks or shutdown can block.
                torrent.set_maglev_no_seed(true);
            }
            progress(Progress {
                downloaded: state.progress_bytes,
                total: state.total_bytes,
                uploaded,
            });
            if stop {
                return Ok(());
            }
            // Wake on the final piece instead of delaying publication by
            // a full progress tick. A periodic snapshot still observes errors.
            tokio::select! {
                result=torrent.wait_until_completed(), if !options.seed => result?,
                _=tokio::time::sleep(Duration::from_millis(200))=>(),
            }
        }
    };
    let result = tokio::select! {biased; _=cancel.cancelled()=>Err(anyhow::anyhow!("cancelled")), result=run=>result};
    session.stop().await;
    ownership.drain().await;
    result
}

/// Recheck the pieces of an existing download locally. Never repairs data.
pub async fn verify(source: &str, output: &Path, options: &Options) -> Result<()> {
    let src = parse(source)?;
    let lock = storage::lock(output)?;
    let cache = output.join(storage::CACHE);
    let bytes = if cache.try_exists()? {
        storage::load(&cache, source).await?
    } else if let source::Source::PrivateMetainfo(data) = &src {
        data.0.clone()
    } else if let source::Source::File(p) = &src {
        read_meta(Path::new(p)).await?
    } else {
        bail!("missing saved torrent metadata")
    };
    let hash = torrent_from_bytes(&bytes)?.info_hash;
    match src {
        source::Source::Magnet(m) => {
            ensure!(hash.as_string() == m.info_hash, "magnet hash mismatch")
        }
        source::Source::File(p) if Path::new(&p).try_exists()? => ensure!(
            hash == torrent_from_bytes(&read_meta(Path::new(&p)).await?)?.info_hash,
            "torrent source changed"
        ),
        _ => (),
    }
    let root = output.to_owned();
    let only = options.only_files.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        storage::verify(&root, &bytes, only.as_deref())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn metadata_read_enforces_actual_limit_and_file_type() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("source");
        std::fs::write(&path, b"1234")?;
        assert_eq!(read_bounded(&path, 4).await?.as_ref(), b"1234");
        assert!(read_bounded(&path, 3).await.is_err());
        assert!(read_bounded(root.path(), 4).await.is_err());
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&path, &alias)?;
            assert!(read_bounded(&alias, 4).await.is_err());
        }
        Ok(())
    }

    #[test]
    fn small_limits_do_not_disconnect_peers() {
        assert_eq!(limit(0), None);
        assert_eq!(limit(1).unwrap().get(), 16 * 1024);
        assert_eq!(
            librqbit::limits::burst_for(limit(512 * 1024).unwrap()).get(),
            64 * 1024
        );
    }

    #[test]
    fn embedded_search_metainfo_forces_private_discovery() -> Result<()> {
        let info =
            "4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:12345678901234567890ee";
        let file = format!("d8:announce26:https://example.org/secret{info}");
        let text = source::private_file(file.as_bytes())?;
        assert!(source::restricted_magnet(&text));
        let src = parse(&text)?;
        assert!(!format!("{src:?}").contains("secret"));
        let opts = settings(&src, &Options::default())?;
        assert!(opts.private_discovery && opts.disable_web_seeds && opts.initial_peers.is_none());
        assert!(source::private_file(format!("d{info}").as_bytes()).is_err());
        assert!(parse("mgl-private:bad").is_err());
        Ok(())
    }

    #[test]
    fn private_restriction_suppresses_public_discovery() {
        let src=parse("magnet:?xt=urn:btih:1111111111111111111111111111111111111111&tr=https%3A%2F%2Ftracker.example%2Fa&x.maglev.private=1").unwrap();
        let opts = settings(
            &src,
            &Options {
                initial_peers: vec![SocketAddr::from(([127, 0, 0, 1], 3333))],
                trackers: vec!["https://extra.example".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            opts.private_discovery
                && opts.initial_peers.is_none()
                && opts.trackers.is_none()
                && opts.disable_web_seeds
        );
    }

    #[test]
    fn supplemental_trackers_are_available_to_public_metadata_lookup() -> Result<()> {
        let src = parse("1111111111111111111111111111111111111111")?;
        let source::Source::Magnet(m) = &src else {
            panic!()
        };
        for private in [false, true] {
            let opts = settings(
                &src,
                &Options {
                    disable_dht: true,
                    private,
                    trackers: vec!["https://supplement.example/a".into()],
                    ..Default::default()
                },
            )?;
            let uri = discovery_uri(m, &opts)?;
            assert_eq!(uri.contains("supplement.example"), !private);
        }
        Ok(())
    }

    #[test]
    fn malformed_piece_length_is_an_error() {
        let meta = torrent_from_bytes(
            b"d4:infod6:lengthi1e4:name1:a12:piece lengthi0e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
        )
        .unwrap();
        assert!(meta.info.data.validate().is_err());
    }
}
