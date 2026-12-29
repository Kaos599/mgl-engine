use super::*;
use mgl_engine::search::{Download, Indexer, Query, Search};
use std::time::Duration;

#[derive(clap::Args)]
pub(super) struct Args {
    query: String,
    /// Built-in ID, ID=mirror, or named Torznab server. Repeat or comma-separate.
    #[arg(long, value_delimiter = ',')]
    indexer: Vec<String>,
    /// all, movies, tv, anime, music, apps, games, books, other or adult.
    #[arg(long, default_value = "all")]
    category: String,
    /// best, seeders, newest, size or name.
    #[arg(long, default_value = "best")]
    sort: String,
    /// Maximum results per indexer.
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long, default_value_t = 1)]
    page: usize,
    /// Torrents-CSV cursor returned by the preceding page.
    #[arg(long)]
    after: Option<u64>,
    /// Per-indexer timeout in seconds.
    #[arg(long, default_value_t = 8)]
    timeout: u64,
    /// Inclusive lower size bound in bytes.
    #[arg(long)]
    min_size: Option<u64>,
    /// Inclusive upper size bound in bytes.
    #[arg(long)]
    max_size: Option<u64>,
    /// Keep results with zero known seeders.
    #[arg(long)]
    include_dead: bool,
    /// Restrict TPB to trusted uploaders. Other providers are unchanged.
    #[arg(long)]
    trusted_only: bool,
    /// Allow adult sources and categories.
    #[arg(long)]
    adult: bool,
    /// Include adult results when searching all categories.
    #[arg(long, requires = "adult")]
    adult_in_all: bool,
    /// Download the result matching this exact selection token.
    #[arg(long)]
    select: Option<String>,
    /// Output file for direct links, directory for torrents.
    #[arg(long, short, requires = "select")]
    output: Option<PathBuf>,
    /// Queue the selected result without starting a worker.
    #[arg(long, requires = "select")]
    enqueue: bool,
    #[arg(long, requires = "select")]
    no_dht: bool,
    #[arg(long, requires = "select")]
    no_trackers: bool,
    #[arg(long, requires = "select")]
    no_web_seeds: bool,
    /// Initial peer for a public torrent.
    #[arg(long, requires = "select")]
    peer: Vec<std::net::SocketAddr>,
    #[arg(long, requires = "select")]
    listen: Option<std::net::SocketAddr>,
}

pub(super) enum Outcome {
    Report(Value, u8),
    Job(Id, bool),
}

fn indexer(value: &str) -> Result<Indexer> {
    if let Some((id, base)) = value.split_once('=') {
        return Indexer::mirror(id, base).map_err(|_| Error::InvalidInput);
    }
    if let Ok(p) = Indexer::builtin(value) {
        return Ok(p);
    }
    let name = value.strip_prefix("torznab:").unwrap_or(value);
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return Err(Error::InvalidInput);
    }
    let prefix = format!("MGL_TORZNAB_{}", name.to_ascii_uppercase());
    let base = std::env::var(format!("{prefix}_URL")).map_err(|_| Error::InvalidInput)?;
    let key = std::env::var(format!("{prefix}_KEY")).unwrap_or_default();
    Indexer::torznab(name, &base, &key).map_err(|_| Error::InvalidInput)
}

pub(super) async fn execute(args: Args, e: &Engine) -> Result<Outcome> {
    if e.config()?.offline {
        return Err(Error::InvalidState);
    }
    let mut query = if args.indexer.is_empty() {
        Query::defaults(args.query)
    } else {
        Query::new(
            args.query,
            args.indexer
                .iter()
                .map(|v| indexer(v))
                .collect::<Result<_>>()?,
        )
    };
    query.category =
        serde_json::from_value(json!(args.category)).map_err(|_| Error::InvalidInput)?;
    query.sort = serde_json::from_value(json!(args.sort)).map_err(|_| Error::InvalidInput)?;
    query.limit = args.limit;
    query.page = args.page;
    query.after = args.after;
    query.min_size = args.min_size;
    query.max_size = args.max_size;
    query.timeout = Duration::from_secs(args.timeout);
    query.hide_dead = !args.include_dead;
    query.trusted_only = args.trusted_only;
    query.adult = args.adult;
    query.adult_in_all = args.adult_in_all;
    let engine = Search::new().map_err(|_| Error::Http)?;
    let reply = engine
        .search(&query)
        .await
        .map_err(|_| Error::InvalidInput)?;
    let failed = reply.sources().iter().all(|s| s.error.is_some());
    if failed || args.select.is_none() {
        return Ok(Outcome::Report(json!(reply), u8::from(failed)));
    }
    let token = args.select.as_deref().unwrap();
    let hit = reply
        .results()
        .iter()
        .find(|r| r.selection == token)
        .ok_or(Error::Missing)?;
    let id = &hit.id;
    let download = match reply.resolve(id).await {
        Ok(d) => d,
        Err(error) => {
            return Ok(Outcome::Report(
                json!({"error":error,"message":"Could not resolve the selected search result"}),
                1,
            ));
        }
    };
    let req = match download {
        Download::Direct(url) => {
            let parsed = url::Url::parse(&url).map_err(|_| Error::InvalidInput)?;
            Request::Http(http::Request {
                url,
                output: args.output.unwrap_or_else(|| default_file(&parsed)),
                ..Default::default()
            })
        }
        torrent => {
            let (source, private) = match torrent {
                Download::Magnet(m) => {
                    let private = m.split('&').any(|f| f == "x.maglev.private=1");
                    (m, private)
                }
                Download::PrivateFile(bytes) => (
                    torrent::source::private_file(&bytes).map_err(|_| Error::InvalidInput)?,
                    true,
                ),
                _ => unreachable!(),
            };
            if private && (args.no_trackers || !args.peer.is_empty()) {
                return Err(Error::InvalidInput);
            }
            Request::Torrent {
                source,
                output: args.output.unwrap_or_else(|| "torrent-download".into()),
                options: torrent::Options {
                    private,
                    disable_dht: args.no_dht,
                    disable_trackers: args.no_trackers,
                    disable_web_seeds: args.no_web_seeds,
                    initial_peers: args.peer,
                    listen: args.listen,
                    ..Default::default()
                },
            }
        }
    };
    let id = e.enqueue(req, Schedule::default())?;
    Ok(Outcome::Job(id, args.enqueue))
}
