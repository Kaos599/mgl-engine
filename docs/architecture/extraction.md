# Separate protocol effects, queue ownership and host policy

**Decision.** Retain the protocol implementations where they move or verify bytes. Give the standalone queue a local transactional store and a worker lock. Export pure host rules in mgl-policy. Put integrations that can create work, observe device state or process completed files behind separate host or feature boundaries.

**Reason.** In [Maglev v1.8](../../MIGRATION.md) the JNI singleton owns one runtime and one torrent session. Kotlin drives startup, configuration, periodic polls, retries, media joins and publication. A direct export of that singleton would require Android even for an HTTP client and would leave essential decisions without a caller.

## Owners and handoffs

| Owner | Receives | Must return or preserve |
| --- | --- | --- |
| mgl-engine | Typed request, schedule, control intent and a private local directory | Durable identity, state, real progress, events and worker exclusivity |
| mgl-http | URL, private state, destination, header policy, ranges, limits and optional digest | Completed file or restart evidence. A transfer must never splice a changed response onto an old prefix. |
| mgl-torrent | Validated magnet or metainfo, dedicated output directory, file selection, discovery and seed options | Checked pieces and bound metadata. A file's existence alone does not prove that the file belongs to the torrent. |
| mgl-policy | Host observations and current facts | Pure decisions about start order, holds, limits, admission and recovery. No background service runs inside the policy crate. |
| Optional processing | A session handle, explicitly selected media or authorized inputs | Separate lifetimes for playback, post-processing and delivery |
| Host | Platform capabilities and user intent | Secrets, lifecycle, network observations, notification rules, time zone changes, volume identity, delivery receipts and wakeups |

An HTTP sidecar, a torrent resume record and the queue each describe different facts. Never infer completion from the queue's last byte count. Reconcile interruption after publication against a receipt or verified pieces. Cancel and remove must remain distinct from deleting payloads. Fail visibly when metadata is unreadable or conflicts with another request.

## Android migration order

1. Keep the existing app store and worker as the only writers. Capture redacted bridge inputs, effective settings, pause ownership and resulting snapshots from deterministic fixtures. Compare MGL on a separate directory. Never run both engines against the same partial file.
2. Translate requests, selected-file indices, progress and error codes in a versioned adapter. Map the app's transfer instance and hash to the new queue ID. Persist that mapping before allowing a late pause, deletion or retry. Keep passwords and signed URLs out of logs and public sidecars.
3. On startup, apply user shutdown and pause first. Re-evaluate required VPN, Wi-Fi, captive portal, power, storage and schedule holds in one pass. Install new holds before clearing old ones. A VPN hold also requires stopping sockets, trackers and discovery. An HTTP pause alone cannot enforce this policy.
4. For direct downloads, test resume, disappearance of removable storage and exhaustion of the reserve. For a Storage Access Framework tree, persist the chosen grant, staging identity and copy obligation. Verify the destination before clearing that obligation. Retain the staged source on a failed or ambiguous copy.
5. Verify process death during each handoff, including ticketed torrent add, mux, remove and queued retry. Rehearse rollback to the old engine before converting existing sessions. The current queue has no automatic v1.8 profile importer.
6. Verify all Android ABIs on devices or emulators. Test ARMv7 startup on older kernels, 16 KiB pages on supported devices, TLS without Java verifier initialization, VPN changes, Doze, foreground-service limits and low memory. An NDK build alone covers none of those runtime checks.

## Other clients

Use the Rust API directly for a desktop host. Test exclusive ownership, single-volume publication, case and alias collisions, no-replace semantics and recovery on each target filesystem. Optional playback uses bearer URLs scoped to a running listener. Do not expose them in traces or persist them.

A future C boundary can expose an opaque engine handle, explicit buffer ownership, tagged errors and a bounded event receiver. Catch unwinding at every exported function, document thread affinity and provide deterministic cancellation and join before freeing a handle. Swift can consume that boundary through a module map or XCFramework. Validate device and simulator builds separately and account for iOS background execution limits. This is a design proposal. No C or Swift ABI stability is claimed.

## Performance and verification risks

The original Android runtime uses 2–6 async workers (at most four on a low-memory device), 32 blocking threads and a five-second idle timeout. Its HTTP driver batches progress and sidecar writes. The portable queue, independent torrent sessions, TLS setup, file rechecks and a completion digest can change startup cost, disk traffic and memory. Compare matched payload, concurrency, release flags, storage, warm/cold cache and verification policy. Keep app startup and notifications out of the transfer benchmark.

The [model suite](../../formal/README.md) checks finite specifications. The migration gates also require behavior tests on real sockets and files, actual kill/restart cases and platform-specific device runs.

## Feed and media inputs

Optional crates accept data supplied by the embedding application. A feed poller should cap the fetched bytes at `mgl_feeds::MAX_BYTES` before parsing, validate the final redirect location and pass only UTF-8 XML. The parser rejects DTDs, malformed XML, nested items and trees over 100,000 nodes. A magnet or enclosure is a candidate. Apply discovery, local-network, proxy and transport policies before fetching it. In particular, the feed parser can return HTTP links that a stricter HTTPS-only metadata fetcher must refuse.

Use one GUID history per feed. On first poll pass `None` to `select` to record the feed without downloading old entries. For later polls pass the GUID history and the union of committed and in-flight episode keys for that rule. Reserve the earliest match, and atomically persist new GUIDs and pending adds. Mark the episode permanently seen only after admission. When several rules can match, choose the first applicable rule before scheduling any work. Rust regex syntax omits Java lookarounds and backreferences. An invalid pattern never matches, so hosts should validate user-supplied exclusion rules before enabling a feed.

Pass request and response observations to mgl-sniffer. Playlist MIME can override a misleading file extension. Treat this result as an input to a protocol probe, never evidence of access rights or a safe payload. Keep the original query and the authorized request context in memory. Do not log the source address. Frame discovery, playlist parent grouping and cookie management remain outside this classifier.
