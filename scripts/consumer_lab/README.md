# Independent Linux consumers and peer recovery

Run these optional checks from the repository root on Linux x86-64. Use disposable local storage and trusted checkouts. The clients use synthetic data. The Python peer binding is a test dependency only. No external tracker, swarm or download host is needed.

## Rust clients

Use Python 3.12 and stable Rust with a C compiler. Cargo may fetch packages while resolving three new lockfiles. On a machine with the dependencies and Git revision already cached, set `CARGO_NET_OFFLINE=true`.

```sh
python3 scripts/consumer_lab/run.py . --rev 05be8e4b35df42ac5e72a171aa32ea80e850a5a0
```

Omit `--rev` to use HEAD. The checkout must contain the commit. Each client has a new temporary Cargo root, one pinned local Git dependency on MGL and no workspace patches. The runner shares build products, checks the normal and build dependency trees, then runs each executable. It uses the native Linux target and debug profile. The fixture deliberately inspects current package names. Investigate any future dependency change that triggers the assertions.

| Client | Expected MGL crates | Exercise |
| --- | --- | --- |
| direct | mgl-http and mgl-policy | Compare a segmented download with an independently generated 16,777,317-byte payload. Reject a gap or overlap in the HTTP ranges. |
| queue | mgl-engine, mgl-http and mgl-policy | Repeat the transfer with the HTTP-only engine, reopening the queue before dispatch and verification. |
| torrent | mgl-engine, mgl-torrent and mgl-policy | Queue a magnet from a local TCP seed, close and reopen the database, compare 17 pieces after transfer, shut down the seed, detect one flipped byte offline and verify the restored file. |

## Cross-client BitTorrent test

The Linux x86-64 portability job runs this fixture against the debug CLI. Use an isolated CPython 3.12 environment with the pinned libtorrent-rasterbar wheel. The packaged CLI can replace `target/release/maglev` in the last command.

```sh
cargo build --locked --release -p mgl-cli
peer_venv=$(mktemp -d)
python3 -m venv "$peer_venv"
"$peer_venv/bin/python" -m pip install --only-binary=:all: --require-hashes -r scripts/consumer_lab/peer-requirements.txt
"$peer_venv/bin/python" scripts/independent_peer.py target/release/maglev
```

The fixture creates a deterministic 8,388,721-byte v1 torrent with 128 KiB pieces. It supplies two explicit loopback peers. Initially only the first serves the torrent. The lab kills the worker during download, removes the first seed, reads the partial payload, counts intact pieces and changes one byte in an intact piece. A replacement seed then serves the restarted worker. The upload counter must cover all missing and damaged pieces while saving at least 512 KiB relative to a full download.

The lab removes both source torrents before connecting an empty third libtorrent session to MGL. The receiver must obtain the original bytes. MGL must exit at a configured ratio of one, report completion and pass offline verification. The ratio applies to the restarted invocation. These tests cover process termination and restart with an alternate peer. Live failover, power loss and multi-host networks need separate tests.
