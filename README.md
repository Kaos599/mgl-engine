<div align="center">

<img src="docs/images/engine.svg" alt="Maglev Engine, the Rust download core behind Maglev" width="100%">

<p>
  <a href="#install-maglev"><strong>Install</strong></a> ·
  <a href="#terminal"><strong>Terminal</strong></a> ·
  <a href="#search-indexes"><strong>Search</strong></a> ·
  <a href="docs/agents.md"><strong>Agents</strong></a> ·
  <a href="#embed-in-rust"><strong>Rust SDK</strong></a> ·
  <a href="docs/validation.md"><strong>Tests</strong></a>
</p>

<h3>Maglev Engine is the open-source Rust download core behind <a href="https://github.com/Kaos599/Maglev">Maglev</a>.</h3>

Anyone can use it to build applications with resumable HTTP downloads, BitTorrent and indexer search under <a href="LICENSE">GPL-3.0-only</a>.

<p>
  <a href="https://github.com/Kaos599/mgl-engine/actions/workflows/check.yml"><img alt="Checks on dev" src="https://img.shields.io/github/actions/workflow/status/Kaos599/mgl-engine/check.yml?branch=dev&amp;style=flat-square&amp;label=checks&amp;labelColor=05070A&amp;color=CCFF00"></a>
  <a href="npm/PACKAGING.md"><img alt="macOS, Windows and Linux" src="https://img.shields.io/badge/desktop-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-00E5FF?style=flat-square&amp;labelColor=05070A"></a>
  <a href="docs/terminal.md"><img alt="Rust and Ratatui" src="https://img.shields.io/badge/terminal-Rust%20%2B%20Ratatui-E8ECEF?style=flat-square&amp;labelColor=05070A"></a>
  <a href="LICENSE"><img alt="GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-CCFF00?style=flat-square&amp;labelColor=05070A"></a>
</p>

</div>

## Install Maglev

### npm or Bun

Choose **one** command. On macOS, Windows and Linux (including Debian), your package manager selects the x64 or Arm64 binary automatically.

**npm**

```sh
npm install -g @kaos599/maglev
```

**Bun**

```sh
bun add -g @kaos599/maglev
```

Run `maglev --version` to check the installation, then `maglev` to start. The [launcher](https://www.npmjs.com/package/@kaos599/maglev) needs Node.js on your PATH, even with Bun. Keep optional dependencies enabled.

### Standalone installer without Node.js

**Choose your terminal and paste one block.** The installer detects your CPU, verifies the download and installs [Maglev 0.1.0 RC 1](https://github.com/Kaos599/mgl-engine/releases/tag/v0.1.0-rc.1) for your user. No admin access, GitHub login, Node.js, Python or Rust required.

**macOS or Linux** · Terminal, zsh or bash

```sh
export PATH="$HOME/.local/bin:$PATH"
curl -fsSL https://raw.githubusercontent.com/Kaos599/mgl-engine/main/install.sh | sh
```

**Windows** · PowerShell

```powershell
irm https://raw.githubusercontent.com/Kaos599/mgl-engine/main/install.ps1 | iex
```

**Start Maglev** with `maglev`. Check the install with `maglev --version` → `maglev 0.1.0`. On macOS or Linux, add the `export` line above to `~/.zshrc` or `~/.bashrc` if a new terminal cannot find Maglev.

These commands run the [shell](install.sh) or [PowerShell](install.ps1) installer. This prerelease lacks Apple notarization and a Windows publisher signature. You can also [download a ZIP](docs/install.md#standalone-downloads) and verify it yourself.

[Install with Bun or npm](docs/install.md#bun-or-npm) · [Troubleshooting](docs/install.md#troubleshooting) · [Upgrade or remove](docs/install.md#upgrade-or-remove) · [Build from source](#build-from-source-and-try-the-cli) · [Maintainer packaging guide](npm/PACKAGING.md)

## Terminal

<p align="center">
  <img src="docs/images/maglev.png" alt="Maglev terminal search with the train, indexer count and keyboard shortcuts" width="88%">
</p>
<p align="center">
  <a href="docs/images/maglev-indexers.png"><img src="docs/images/maglev-indexers.png" alt="Choose search indexers" width="32%"></a>
  <a href="docs/images/maglev-transfers.png"><img src="docs/images/maglev-transfers.png" alt="Track a transfer and verify its saved file" width="32%"></a>
  <a href="docs/images/maglev-settings.png"><img src="docs/images/maglev-settings.png" alt="Configure worker limits and terminal preferences" width="32%"></a>
</p>
<p align="center"><sub>Indexers · Transfers · Settings</sub></p>

| Use Maglev as | Get started |
| --- | --- |
| **A terminal download manager** | Launch `maglev`. Search, queue a batch, pause and resume files, then verify their contents. [Keyboard guide](docs/terminal.md) |
| **A CLI for scripts and agents** | Run `maglev --json describe`. Discover the commands, options, aliases and exit codes without a TTY. [Agent examples](docs/agents.md) |
| **An engine for your application** | Embed the Rust library, choose protocols and connect your own interface to the durable queue. [Working client](examples/sdk/src/main.rs) |

Type a title or paste a URL, magnet or torrent path. Press <kbd>F2</kbd> to choose who receives a search, <kbd>Enter</kbd> to submit, <kbd>Tab</kbd> for transfers, <kbd>Shift</kbd> + <kbd>Tab</kbd> for settings and <kbd>F1</kbd> for help. See the [50-question UX review](docs/ux-review.md) for workflows and limitations.


## Build from source and try the CLI

Build with current stable Rust, a native C/C++ toolchain, CMake and Perl. Cargo builds bundled SQLite and TLS dependencies. The development code is on `dev`. Clone that branch and build the CLI from source.

```sh
git clone --branch dev https://github.com/Kaos599/mgl-engine.git
cd mgl-engine
cargo build --locked -p mgl-cli --release
export PATH="$PWD/target/release:$PATH"
export MGL_STATE_DIR="$HOME/.mgl"
maglev download https://example.org/ --output example.html --segments 4
maglev --json list
maglev status 1
maglev verify 1
maglev stats
```

<details>
<summary><strong>Manage jobs, bandwidth, privacy and queue recovery</strong></summary>

Use the returned job ID on an existing queue. For a trusted torrent file, enqueue a selection and run a foreground worker. File indices start at zero.

```sh
maglev add ./dataset.torrent --output ./dataset --files 0,2 --first 2 --enqueue
maglev run --watch
```

Use a second terminal with the same state directory. The following example controls job 2.

```sh
maglev pause 2
maglev resume 2 --enqueue
maglev config --parallelism 2 --download-bps 4000000
maglev config --offline true
maglev config --offline false
maglev cancel 2
maglev status 2
maglev remove 2
```

- The default directory is `.mgl` under the current directory. Use `--state-dir` or `MGL_STATE_DIR` for a shared queue. Keep it private. Full requests are stored in plaintext. See [SECURITY.md](SECURITY.md).
- `download`, `add` and `resume` normally try to drain all ready jobs. With an existing worker they submit and return a snapshot. Use `--enqueue` to submit only. `run` recovers interrupted work. `run --watch` waits for more jobs and future schedules. Interrupt the worker to checkpoint. A foreground worker must be running to make progress.
- `--priority` chooses which waiting job starts first. `--not-before` takes Unix seconds. `--limit` sets a per-transfer byte rate. Global budgets divide evenly across configured slots. Set at least 16384 bytes/s per torrent slot when limiting. Use `--sha256` with an independently verified expected HTTP digest. HTTP headers and proxies are available through `-H` and `--proxy`. Avoid passing secrets through shell history.
- Give each torrent a dedicated, trusted directory. `add` accepts a local torrent, magnet, hex info hash or a supported HTTPS torrent URL. Supply initial peer addresses with repeatable `--peer IP:PORT` and set the listener with `--listen IP:PORT`. Use `--no-trackers` or `--no-web-seeds` to control those sources. Use `--private` for restricted discovery, `--no-dht` to disable DHT, `--sequential` to prefer piece order and `--seed` to stay active after completion. Add `--seed-ratio-limit 1.5 --seed-time-limit-mins 30` to stop at either threshold. [Seed counters](docs/torrent.md) reset when the transfer restarts.
- Wait for `active: false` after a stop. Cancellation is terminal. Removal forgets a stopped record. Neither operation deletes published files. HTTP cancellation discards private partials. Torrents retain data and resume information. Verify a completed job after stopping any external worker, even an idle `run --watch` process.
- `--json` prints a machine-readable result. Exit 0 indicates success or accepted intent. A background job can fail later. Exit 1 indicates a transfer, storage or verification failure, 2 invalid input, 3 missing ID, 4 ownership or state conflict, and 130 a graceful interruption. With `--json`, invalid command arguments return a JSON error on stdout.

</details>

## Search indexes

```sh
maglev indexers
maglev search "Ubuntu 24.04" --category apps --indexer archive
maglev --json search "Ubuntu" --indexer archive,linuxtracker --sort seeders --limit 20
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

The Rust library extracts resumable HTTP(S) and BitTorrent v1 drivers from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/v1.8). See the [verification report](REPORT.md) for measured results and [parity matrix](PARITY.md) for integration limits.

- [Queue ownership, recovery, events and versioning](docs/architecture/queue.md)
- [Source inventory](MIGRATION.md) and [architecture decisions](docs/architecture/extraction.md)
- [Formal models](formal/README.md), [performance lab](benchmarks/README.md), [roadmap](ROADMAP.md) and [contributor checks](CONTRIBUTING.md)

## License and credits

Maglev Engine is distributed under [GPL-3.0-only](LICENSE). The train and wordmark come from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/v1.8/assets/brand). Original Maglev contributors and the authors of [rqbit](https://github.com/ikatson/rqbit) retain their rights. See [the patch ledger](vendor/librqbit/MAGLEV_PATCH.md) and [file inventory](docs/torrent-inventory.tsv) for upstream attribution and changes. Vendored components retain their own notices.
