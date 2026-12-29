# Search torrent and media indexes with Maglev

The CLI includes Maglev v1.8's 46 built-in search providers and a Torznab
connector. Use only sources and content you have permission to access. The
shipped list is a snapshot. Services can change their pages, go offline or
require a browser check.

## Look up a title

```sh
maglev indexers
maglev search "Ubuntu 24.04" --indexer archive --category apps
maglev --json search "Ubuntu" --indexer archive,linuxtracker --sort seeders --limit 20
maglev search "Pride and Prejudice" --indexer gutenberg
```

Without `--indexer`, the query goes to Knaben, Internet Archive, Nyaa, YTS,
Project Gutenberg and LibriVox, subject to category selection. Supplying
indexers replaces that list. Repeat the flag or separate IDs with commas.
The order breaks ties. Use `--indexer archive=https://mirror.example.org`
to replace a built-in endpoint for one invocation. Queries to EZTV also
use IMDb to identify the series. Use only a trusted mirror.

- `--sort` accepts `best`, `seeders`, `size`, `newest` or `name`. Best match
  favors titles containing every search word, then seeder count.
- `--category` accepts `all`, `movies`, `tv`, `anime`, `music`, `apps`, `games`,
  `books`, `other` or `adult`. It selects eligible sources and provider-specific
  query parameters. Some sites have no server-side category filter.
- Known zero-seed results are hidden unless you use `--include-dead`.
  `--min-size` and `--max-size` take inclusive byte counts. Results with
  unknown sizes or counts survive those filters.
- `--limit` is per provider (1–100, default 50). Pages start at 1.
  For Torrents-CSV, pass the previous source's `next_cursor` as `--after`
  with the next page. `--timeout` allows 1–60 seconds per source (default 8).
- `--trusted-only` filters TPB uploaders. `maglev indexers --adult` includes
  adult-only providers. Adult queries require `--adult`. Mixing those results
  into the all category also requires `--adult-in-all`. Labels and title
  heuristics cannot guarantee content suitability.
- A reply contains `results` and `sources`. Each source has a count, elapsed
  milliseconds and optional error. An answered empty query returns success.
  Partial failures keep other results. All sources failing returns exit 1.
  Invalid options or no eligible provider return 2. Offline mode blocks CLI searches.

## Jackett and Prowlarr

Name each endpoint with an environment variable pair. For the name
`home`, set `MGL_TORZNAB_HOME_URL` and provide `MGL_TORZNAB_HOME_KEY`
through a secret manager or a hidden shell prompt. For example, in Bash.

```bash
export MGL_TORZNAB_HOME_URL='http://127.0.0.1:9696/1/api'
read -rs -p 'Indexer key ' MGL_TORZNAB_HOME_KEY
export MGL_TORZNAB_HOME_KEY
maglev --json search "Ubuntu" --indexer home
unset MGL_TORZNAB_HOME_KEY
```

Use the Torznab feed address from the configured indexer. A Jackett example
is `http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api`.
Copied search parameters and API keys in the URL are stripped. Keep the key
separate. Use HTTPS outside trusted loopback. To distinguish a named server
from a built-in ID, use `--indexer torznab:home`. CLI names use ASCII letters,
digits and underscores. Multiple named servers may participate in one query.

## Download a selected result

Inspect the result's title, sources, warning and privacy policy. Copy its
`selection` token and repeat the query with the same indexers and filters.

```sh
maglev --json search "Ubuntu" --category apps --indexer archive
maglev search "Ubuntu" --category apps --indexer archive --select TOKEN --output ./ubuntu --enqueue
maglev run
maglev verify 1
```

Replace `TOKEN` and the job ID with your actual values. The CLI searches
again and checks the result identity, provider, endpoint and privacy policy.
Changed or missing selections return exit 3. Refresh the listing if that
happens. A token checks consistency. It cannot authenticate content. The CLI never
chooses a result solely by position. For direct Gutenberg and LibriVox results
`--output` is a file. For torrents it is a dedicated directory. Without
`--enqueue` the CLI tries to drain ready jobs as with `maglev add`.

The CLI omits raw magnets, tracker URLs and download links from result JSON.
Treat titles, info hashes and provider names as sensitive too. A private
result without an allowed tracker or file stays unavailable, even if a
public duplicate exists. Explicitly private magnets use one supplied tracker.
A private file is fetched on selection, checked against the advertised hash
and stored with the private queue record. It must supply a tracker. Never
share the state or resume files. Unclassified results receive no extra public
trackers but can use ordinary discovery until the torrent flags are known.
Use `--no-dht` to disable DHT.

## Use the Rust API

Add `search` to the `mgl-engine` features alongside one or both download
protocols. A search-only client can depend on `crates/mgl-search` directly.

```rust
use mgl_engine::search::{Indexer, Query, Response, Search};

async fn find(client: &Search, text: &str) -> Result<Response, mgl_engine::search::Error> {
    let query = Query::new(text, vec![Indexer::builtin("archive")?]);
    client.search(&query).await
}
```

Construct the reusable client with `Search::new()?`. Use `Query::defaults`
to opt into the six defaults, `Indexer::torznab` to add a named endpoint
and `Indexer::categories` to restrict an indexer. Three consecutive failures
pause a source for five minutes within that client. A CLI invocation creates
a fresh client. `search_with_progress` reports each settled source. Drop
the search future to cancel outstanding requests.

After the caller chooses a hit, call `response.resolve(&hit.id).await?`
on the same response. Use `Download::Direct(url)` with an HTTP request,
`Download::Magnet(source)` with a torrent request, and
`Download::PrivateFile(bytes)` with `torrent::source::private_file(&bytes)?`
as the torrent source and private discovery enabled. Do not reconstruct
a magnet from the hash. That discards privacy and source information.

## Transport and verification

The search client bounds responses to 4 MiB for listings and 10 MiB for
torrent metadata. It rejects redirects and reports blocked sources. Shipped
HTTPS endpoints honor `HTTPS_PROXY` and `NO_PROXY`. Explicit mirrors and
Torznab endpoints connect directly and can access the LAN. Set
`MGL_SEARCH_CA_FILE` to a trusted PEM certificate bundle to add search TLS
roots where supported. Transfer clients have their own network settings.
The port excludes interactive browser challenges, persistent site cookies,
signed remote catalog updates and Android UI and history.

```sh
cargo test --locked -p mgl-search -p mgl-cli
MAGLEV_CHECKOUT=/path/to/Maglev-v1.8 cargo test --locked -p mgl-search -- --include-ignored
```

The second command also replays Maglev's saved responses for the built-in
providers and Torznab. The local CLI tests serve synthetic OPDS and Torznab
responses and verify transfers using a local HTTP origin and a loopback peer.
No public swarm or personal API key is needed.
