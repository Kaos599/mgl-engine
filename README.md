# MGL Engine

MGL is a Rust library and command line client for resumable HTTP(S) and BitTorrent v1 downloads. It extracts the transfer drivers from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/v1.8). The engine runs independently of the Android application. This is a development build. See the [verification report](REPORT.md) for measured results and [PARITY.md](PARITY.md) for differences and integration limits.

## Interactive terminal

On Linux and macOS, run `mgl tui` with Python 3.10+ and curses. Search, paste
a link or drop a local torrent path. Mark rows with Space, press D to review
the batch and confirm with Enter. Tab opens transfers and ? shows the keys.
See the [terminal guide](docs/terminal.md) for setup, indexers and worker controls.

## Try the CLI

Build with current stable Rust, a native C/C++ toolchain, CMake and Perl. Cargo builds bundled SQLite and TLS dependencies. The development code is on `dev`. Clone that branch and build the CLI from source.

```sh
git clone --branch dev https://github.com/Kaos599/mgl-engine.git
cd mgl-engine
cargo build --locked -p mgl-cli --release
export PATH="$PWD/target/release:$PATH"
export MGL_STATE_DIR="$HOME/.mgl"
mgl download https://example.org/ --output example.html --segments 4
mgl --json list
mgl status 1
mgl verify 1
mgl stats
```

Use the returned job ID on an existing queue. For a trusted torrent file, enqueue a selection and run a foreground worker. File indices start at zero.

```sh
mgl add ./dataset.torrent --output ./dataset --files 0,2 --first 2 --enqueue
mgl run --watch
```

Use a second terminal with the same state directory. The following example controls job 2.

```sh
mgl pause 2
mgl resume 2 --enqueue
mgl config --parallelism 2 --download-bps 4000000
mgl config --offline true
mgl config --offline false
mgl cancel 2
mgl status 2
mgl remove 2
```

- The default directory is `.mgl` under the current directory. Use `--state-dir` or `MGL_STATE_DIR` for a shared queue. Keep it private. Full requests are stored in plaintext. See [SECURITY.md](SECURITY.md).
- `download`, `add` and `resume` normally try to drain all ready jobs. With an existing worker they submit and return a snapshot. Use `--enqueue` to submit only. `run` recovers interrupted work. `run --watch` waits for more jobs and future schedules. Interrupt the worker to checkpoint. A foreground worker must be running to make progress.
- `--priority` chooses which waiting job starts first. `--not-before` takes Unix seconds. `--limit` sets a per-transfer byte rate. Global budgets divide evenly across configured slots. Set at least 16384 bytes/s per torrent slot when limiting. Use `--sha256` with an independently verified expected HTTP digest. HTTP headers and proxies are available through `-H` and `--proxy`. Avoid passing secrets through shell history.
- Give each torrent a dedicated, trusted directory. `add` accepts a local torrent, magnet, hex info hash or a supported HTTPS torrent URL. Supply initial peer addresses with repeatable `--peer IP:PORT` and set the listener with `--listen IP:PORT`. Use `--no-trackers` or `--no-web-seeds` to control those sources. Use `--private` for restricted discovery, `--no-dht` to disable DHT, `--sequential` to prefer piece order and `--seed` to stay active after completion. Add `--seed-ratio-limit 1.5 --seed-time-limit-mins 30` to stop at either threshold. [Seed counters](docs/torrent.md) reset when the transfer restarts.
- Wait for `active: false` after a stop. Cancellation is terminal. Removal forgets a stopped record. Neither operation deletes published files. HTTP cancellation discards private partials. Torrents retain data and resume information. Verification requires an idle worker and a completed row.
- `--json` prints a machine-readable result. Exit 0 indicates success or accepted intent. A background job can fail later. Exit 1 indicates a transfer, storage or verification failure, 2 invalid input, 3 missing ID, 4 ownership or state conflict, and 130 a graceful interruption. Clap usage errors go to standard error.

## Search indexes

```sh
mgl indexers
mgl search "Ubuntu 24.04" --category apps --indexer archive
mgl --json search "Ubuntu" --indexer archive,linuxtracker --sort seeders --limit 20
```

The CLI searches the six Maglev defaults when no indexer is specified. Use `--indexer` to send the query only to selected sources. The [search guide](docs/search.md) covers provider selection, Jackett and Prowlarr credentials, filters, privacy and queuing a result with `--select`.

## Embed in Rust

Point a dependency at the `mgl-engine` crate. The example pins a reviewed revision. Commit the consumer’s Cargo.lock for reproducible application builds. To track ongoing development, replace the `rev` field with `branch = "dev"`. No crate has been published by this project.

```toml
[dependencies]
mgl-engine = { git = "https://github.com/Kaos599/mgl-engine", rev = "4ee2b44a715e75e08721dee9e01b0f1341ae4b1a", default-features = false, features = ["http"] }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

```rust
use mgl_engine::{CancellationToken, Engine, Request, Schedule, State, http};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let queue = Engine::open(".client-state")?;
    let id = queue.enqueue(Request::Http(http::Request {
        url: "https://example.org/".into(),
        output: "example.html".into(),
        segments: 4,
        ..Default::default()
    }), Schedule::default())?;
    queue.run(CancellationToken::new(), false).await?;
    let job = queue.status(id)?;
    if job.state != State::Complete {
        return Err(format!("Job {id} stopped at {:?}", job.state).into());
    }
    queue.verify(id).await?;
    Ok(())
}
```

The [independent client](examples/sdk/src/main.rs) handles both protocols. Run `python3 scripts/consumer.py` to build it in a fresh project without workspace patches and download from a local server. Add `--git` to test the current committed revision through Cargo’s Git dependency resolver. The [Linux integration lab](scripts/consumer_lab/README.md) also tests isolated clients, interrupted torrent recovery and seeding with a second BitTorrent implementation. Generate API documentation using `cargo doc -p mgl-engine --all-features --no-deps --open`.

| Selectable feature | API and scope |
| --- | --- |
| `http` | [HTTP driver](docs/http.md), typed one-file requests, redirects, cookies, authentication, retries, ranges and proxy handling |
| `torrent` | [Torrent adapter](docs/torrent.md), patched rqbit, peer and tracker controls, selective and sequential transfer |
| `android-boost` | Opt in to the Android HTTP socket routing adapter. The host supplies the network handle. |
| `hls`, `dash` | HTTP playlist and manifest parsing, segment planning and driver support. Hosts finish streams needing platform muxers. |
| `links` | Exposes the HTTP driver's share-link resolver at `mgl_engine::links`. HTTP itself uses these rules. |
| `streaming` | Local partial torrent playback with `StreamServer` |
| `sniffer` | Classify supplied media URLs, responses and observations without a browser |
| `search` | Optional concurrent search, result selection and Torznab. Included in the CLI. |
| `feeds` | RSS and Atom parsing, episode rules and selection. The caller owns polling and seen state. |
| `debrid` | Five provider clients, token handling and pure job transitions. The host owns account storage and job execution. |
| `media`, `subtitles` | MP4 tagging, Ogg Opus writing, lyrics and subtitle cue layout. Use `mgl-media` alone for offline processing. |

The default features are `http,torrent`. For a minimal HTTP build run `cargo build --locked -p mgl-engine --no-default-features --features http`. Substitute `torrent` for a torrent-only build. For Android and iOS, see [consumer overrides and platform constraints](docs/architecture/platforms.md).

## Engineering and provenance

- [Queue ownership, recovery, events and versioning](docs/architecture/queue.md)
- [Source inventory](MIGRATION.md) and [architecture decisions](docs/architecture/extraction.md)
- [Formal models](formal/README.md), [performance lab](benchmarks/README.md), [roadmap](ROADMAP.md) and [contributor checks](CONTRIBUTING.md)

MGL Engine follows Maglev's [GPL-3.0 licence](LICENSE). Original Maglev contributors and the authors of [rqbit](https://github.com/ikatson/rqbit) retain their rights. See [the patch ledger](vendor/librqbit/MAGLEV_PATCH.md) and [file inventory](docs/torrent-inventory.tsv) for upstream attribution and changes. Vendored components retain their own notices.
