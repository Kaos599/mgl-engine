# BitTorrent extraction

The protocol implementation comes from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/de80a1dcf3865e2352f253a4783e006f95d6b5ea/native/maglev-core). Its [patch ledger](../vendor/librqbit/MAGLEV_PATCH.md) covers private discovery, PEX, priority, ratelimits and burst sizes, web seeds, file removal, sparse and delayed opens, tracker changes, interrupted restores, reachability diagnostics, mobile boost, peer encryption, TLS, bitfields, verified receipts, seeding and deletion. Paths and line numbers in that historical document describe Maglev. The [file inventory](torrent-inventory.tsv) records every added, changed and removed file compared to the original crates.io archives, including the complete list of MGL changes.

## API

`mgl_torrent::download(source, directory, options, callback, token)` accepts a local torrent file, a v1 magnet, a hex info hash or a public HTTPS torrent URL. Give each transfer its own private directory. Metadata, tracker URLs and potentially private tracker passkeys live in that directory. Do not mix unrelated files there or allow other writers. A file lock prevents another cooperating process from taking the directory during transfer or verification. Await shutdown after cancellation. The callback reports verified selected piece bytes and upload bytes for the session.

Set `only_files` to nonempty zero-based file indices. A piece can straddle a selected file and a skipped neighbor. Checking and storing that piece needs bytes from both. `priority` sets file order. `sequential` prefers ascending pieces within each file, subject to availability, streaming demand and already reserved pieces. Network completion order can differ. `seed` enables uploads after completion. Upload and download limits are bytes per second with a 16 KiB/s minimum for nonzero values. Zero means unlimited. Set `peer_limit`, `initial_peers`, `trackers` or a socket address in `listen` as needed. Local multicast discovery is off. Public torrents can use DHT, peer exchange and trackers. A marked private magnet uses its own tracker for metadata and suppresses public discovery. Set `private` for unmarked restricted magnets before resolving. Web seeds and exact sources must be public HTTPS. Do not treat P2P addresses or tracker endpoints as equivalent to this HTTP policy.

`download_with_handle` passes an initialized `Arc<ManagedTorrent>` to a second callback. Use the handle for live rate changes, tracker management, priority changes, diagnostics or a piece-aware `stream(file_index).await` reader implementing AsyncRead and AsyncSeek. Keep callbacks short and use a channel to hand the handle to another task. The caller must stop using it after cancellation. The low-level fork is exported as `mgl_torrent::librqbit` for advanced session controls. Callers bypassing the wrapper also assume responsibility for path ownership, discovery and web seed policy.

## Seeding limits

By default, uploads stop when the selected files finish. Enable `seed` or pass `--seed` to keep sharing. With no limits this continues until cancellation. Both limits default to zero, which disables that limit. A positive limit requires seeding. The first limit reached after completion ends the transfer successfully and the queue records it as complete.

```sh
maglev add dataset.torrent --output dataset --seed --seed-ratio-limit 1.5 --seed-time-limit-mins 30
```

```rust
let options = mgl_torrent::Options {
    seed: true,
    seed_ratio_limit: 1.5,
    seed_time_limit_mins: 30,
    ..Default::default()
};
```

The ratio follows [Maglev v1.8](https://github.com/Kaos599/Maglev/blob/v1.8/native/maglev-core/src/engine/tick.rs) and divides uploaded bytes by verified selected bytes. Uploads during download count. A zero denominator gives ratio zero. Only time spent live and finished counts toward the minute limit. The [scheduler](../crates/mgl-policy/src/scheduler.rs) caps each elapsed interval at five seconds to avoid charging long suspension gaps. Limits are sampled with progress, normally every 200 ms. A transfer can overshoot the threshold before its next sample. Use the separate upload rate limit to bound bandwidth.

**Restart accounting** applies to each call to the torrent adapter. The queue saves the configured limits. A worker predating this feature leaves jobs with positive limits queued so it cannot accidentally seed without limits. The adapter tracks upload counter resets within a call. Pausing and resuming a job or restarting the worker starts fresh upload and time counters. Changing any worker configuration can restart a live transfer within the same worker process and reset those counters too. Once a transfer has reached its limit, a worker stop during shutdown still leaves it complete. Explicit cancellation remains terminal. Rechecked data still counts toward verified bytes. Maglev’s lifetime counters and manual limit waivers are outside this adapter.

## Recovery

The adapter [wraps the filesystem backend](../crates/mgl-torrent/src/guarded.rs) and keeps a shared reference to the output lock for every active operation. Storage objects keep only weak references between calls, including after pause, retry or a transition from initialization to live transfer. At shutdown the adapter rejects new I/O and waits for the last active operation to release the lock. This covers a synchronous resize or write that outlasts the session’s one-second shutdown delay. Dropping a transfer future also closes access, but cannot wait. Another transfer may report a busy directory until the pending call finishes. For a clean handoff, cancel the token and await the transfer. A stalled filesystem can delay cancellation indefinitely.

A successful metadata resolution creates an atomically installed `.mgl.resume` file before opening payloads. The versioned record has a SHA-256 checksum over the exact original source string and torrent bytes. It detects accidental corruption and changes in source, including tracker changes. It does not authenticate local files. Maglev's JSON session store and fast-resume bitfields remain in the fork. The portable wrapper uses the engine queue for job state and a full piece recheck on each open. This avoids trusting stale bitfields after a crash. Rechecking large payloads costs disk I/O. A missing local torrent file can be recovered from the record. A replacement with a different info hash fails closed. Verification reads selected pieces without repairing or resizing files. Preserve partial data when cancelling, and resume by running the same source and directory again.

## Provenance and adaptations

All rqbit crates are Apache-2.0. The uTP transport and dual-stack socket helper are version 0.7.0. The other rqbit crates are 9.1.0. License files are included. The two Maglev forks and Maglev's rustls-platform-verifier replacement are copied from the tagged source. Registry archives are pinned below by SHA-256. The Maglev column in the inventory uses tagged files for the two forks and the exact Cargo.lock registry archives for other crates. A dash means that the file is absent from that source. Only rows with a difference between sources are listed.

| Crate | Archive checksum |
| --- | --- |
| librqbit | 4e35a06e481e854f69141928d067406397b3ad7a47bfdc095bc31325f44f5d13 |
| librqbit-core | af3d5c9eec46a17b87123cee6280126056590143dd1bda7743681297e27737eb |
| librqbit-dht | 558e74c5bcbb270fc19e1cf0517c26ed132f96c29b43b41f5ec5ce22470393a3 |
| librqbit-dualstack-sockets | f7189f1ff66ca75055137a38b062ba7df9691d071b7172e5090997c62eb4b4de |
| librqbit-lsd | 0a4c9f1c24581f11813f3ad2a45620be83c01a00f3f99bfc2126c204b523d980 |
| librqbit-peer-protocol | 88b018302dbb1d053dfe34aca20b200e9c434d2bc8ea27e41875771bd31008ef |
| librqbit-tracker-comms | 3753f7f7a0dd00cf9fb088d2ba203c7e4df93028f922b5da5ac42e14cdf9b2e7 |
| librqbit-utp | 4f3bfdc73944bc76cab24d5690a98816770040a654c449edf5ff2b9ba22626aa |

* The [Apple socket patch](../vendor/librqbit-dualstack-sockets/MGL_PATCH.md) selects interface-index binding on iOS. The [workspace override](architecture/platforms.md) must also be declared by an iOS consumer.
* The four registry protocol crates import the patched core by path. This keeps downstream Cargo applications on one copy of core even when the host ignores dependency-level Cargo patches. The DHT peer store uses the maintained `time` crate for UTC timestamps after RUSTSEC-2026-0543. Its RFC 3339 serializer preserves the Maglev JSON wire format without local time-zone dependencies. Maglev's web UI and optional server features remain disabled.
* The registry uTP transport is also linked by path. Its build manifest requires ringbuf 0.5.2 or later in the 0.5 series to resolve [RUSTSEC-2026-0293](https://rustsec.org/advisories/RUSTSEC-2026-0293.html). The workspace locks 0.5.3. Its original Cargo.toml.orig and Apache-2.0 notice are retained.
* MGL adds the sequential option in session.rs, torrent_state/mod.rs, torrent_state/initializing.rs and chunk_tracker.rs. The Maglev app originally stored this setting without an independent piece-order toggle.
* The core length calculations reject zero piece size, overflowing file totals and unrepresentable chunk counts. The adapter additionally checks piece hash count, output paths, conflicting file sizes, existing links and index selection.
* The creator now closes a partial final piece even if the last member is empty and omits the spurious empty hash on exact multiples. The loopback benchmark exposed the tagged fixture creator adding that hash at exactly 16 MiB.
* Non-Unix TLS initialization bypasses the Linux-only provider fallback. The Windows file backend handles short zero-byte writes, reopens lazily created boundary files before sparse marking and dereferences its resize guard explicitly. Native x86-64 Windows checks run in the portability matrix. Removable drives and power loss still require target-specific validation.
* The source and web modules adapt Maglev's source.rs, trackers.rs, engine/add.rs and http_dl/rules.rs. The adapter enforces HTTPS for downloaded metadata, caps it at 10 MiB, disables automatic proxy use for untrusted web seeds and validates parsed URLs. Callers can fetch other torrent files separately. Pure v2 magnets remain unsupported.
* Cargo applications embedding MGL on Android must apply the workspace rustls-platform-verifier patch in their own root to use Maglev's bundled Mozilla trust roots. Cargo does not propagate a dependency's patch table. On desktop, a downstream unpatched build instead uses the platform verifier.

## Verification and measurement

Run `cargo test -p mgl-torrent`. The loopback suite generates a real torrent, disables external discovery and exercises both TCP and uTP-only seeds. No public swarm is contacted. Tests exercise metadata transfer, interruption and resume, offline verification, corruption and refusal to replace unrelated data.

Run `python3 crates/mgl-torrent/benchmarks/compare.py /path/to/clean/Maglev` against tag v1.8. This compares the tagged protocol library directly with the MGL adapter. It excludes Maglev's Android service and app scheduler. Each trial starts a fresh seed and transfers generated bytes, measures time from receiver startup to initialization and verified completion, and checks the destination byte for byte. The return timestamp also includes session shutdown. The default workload is five alternating rounds of 64 MiB using release builds. Use a quiet host and compare repeated runs on identical hardware. See the [development smoke measurements](../benchmarks/torrent/README.md) for observations and limitations.

## Peer exchange and discovery fixtures

MGL filters local addresses before building outbound PEX messages and before applying the peer count cap. The inherited code filtered only the bookkeeping after sending. PEX no longer schedules dropped addresses, and extension ID zero disables outbound exchange. Private and mobile-data suppression still applies. The [scope tests](../crates/mgl-torrent/tests/pex_scope.rs) include mapped IPv4 and link-local addresses.

Local fixtures cover a public hash, a restricted magnet, a private torrent with conflicting tracker URLs, and a BEP 5 node that bootstraps a receiver and supplies its only seed. The DHT test uses the low-level session and an ephemeral IPv4 UDP listener. It supplies a loopback bootstrap instead of the public bootstrap list.

The TCP extension fixture verifies discovery from PEX alone, ignoring dropped peers, restricted metadata and private discovery, repeated handshakes, extension ID changes and explicit withdrawals. Incremental handshakes retain omitted IDs. A disabled extension cannot serialize its payload as a new handshake. The web seed fixture permits one local HTTP URL on the low-level session, checks every requested range and compares all 13 pieces. The standalone adapter separately rejects local HTTP and HTTPS seeds. Its public HTTPS requirement is unchanged.
