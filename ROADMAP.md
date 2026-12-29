# Extraction roadmap

Use [Maglev 1.8 final](https://github.com/Kaos599/Maglev/releases/tag/v1.8), commit `de80a1dcf3865e2352f253a4783e006f95d6b5ea`. The integration target is dev. Work on feature branches. Promotion to main requires explicit approval. Keep release publication separate.

## Implementation record

- [x] Add the [native desktop package checks](.github/workflows/desktop.yml), [npm release procedure](npm/PACKAGING.md) and [50-question keyboard review](docs/ux-review.md). Signing and distribution remain separate release steps.

- [x] Inventory the Rust driver, 123 JNI names, host policies, optional producers and developer boundary in [MIGRATION.md](MIGRATION.md).
- [x] Establish a GPL workspace and independent media and subtitle features in [#1](https://github.com/Kaos599/mgl-engine/pull/1).
- [x] Extract scheduling, rate, connectivity and storage planners with cross-language fixtures in [#2](https://github.com/Kaos599/mgl-engine/pull/2).
- [x] Isolate RSS, Atom and media detection in [#4](https://github.com/Kaos599/mgl-engine/pull/4).
- [x] Extract the HTTP manager and torrent fork, add portable adapters and document vendor differences in [#3](https://github.com/Kaos599/mgl-engine/pull/3).
- [x] Implement a durable queue, foreground worker, CLI, external consumer example, optional debrid clients and partial playback.
- [x] Port the formal suite and model worker ownership. Add platform matrices, dependency checks, controlled servers and peer fixtures.
- [x] Review queue and protocol behavior separately. Cover damaged requests, publication replay, concurrent controls, private discovery, piece repair and database write refusal.
- [x] Establish baseline harnesses and record raw results in [benchmarks](benchmarks/). Use the [parity matrix](PARITY.md) to distinguish implemented behavior from open verification.
- [x] Subscribe to torrent state broadcasts before observing state. Reproduce the lost wake-up deterministically and exercise cross-client repair in Linux CI.
- [x] Check a real 4,097 MiB transfer, two independent consumer resolutions, repeated network holds and three process kills. Record optimized CI comparisons.
- [x] Replace the worker’s timer-dependent completion path with directly awaited task results in [#5](https://github.com/Kaos599/mgl-engine/pull/5). Keep sampling for external commands and intermediate progress.
- [x] Reproduce file-size and descriptor exhaustion and correct HTTP checkpoint admission in [#6](https://github.com/Kaos599/mgl-engine/pull/6).
- [x] Add optional ratio and active-time seeding limits with mixed-worker and late-stop regressions in [#8](https://github.com/Kaos599/mgl-engine/pull/8).
- [x] Link all three Android targets, run 25 tests and CLI recovery on an API 34 x86-64 emulator, isolate the NDK adapter and cross-build Windows ARM64 and iOS in [#9](https://github.com/Kaos599/mgl-engine/pull/9).
- [x] Compare the protocol fork and standalone adapter separately, including offline restart in [#10](https://github.com/Kaos599/mgl-engine/pull/10).
- [x] Test local proxy and TLS handling in [#11](https://github.com/Kaos599/mgl-engine/pull/11). Verify real Linux storage exhaustion and route changes in [#12](https://github.com/Kaos599/mgl-engine/pull/12).
- [x] Exercise local tracker, PEX, DHT and web seed transfers and correct peer exchange in [#13](https://github.com/Kaos599/mgl-engine/pull/13).
- [x] Test three fresh Git clients plus forced restart, piece repair, replacement peer and bounded upload with libtorrent in [#15](https://github.com/Kaos599/mgl-engine/pull/15). See the [observations](benchmarks/linux/05be8e4-consumers.json).
- [x] Reuse decoded metainfo during transfer admission, consolidate bounded local reads and measure the [metadata and resume stages](benchmarks/torrent/README.md#local-metadata-stages).
- [x] Recheck the hosted workflows after the visibility change and verify anonymous Cargo consumption from the public HTTPS Git repository.

- [x] Inventory terminal controls, settings, command flags and verification evidence in the [Maglev validation matrix](docs/validation.md).
- [x] Add the native [Maglev terminal](docs/terminal.md), [agent commands](docs/agents.md), local media classification and [npm and Bun packaging](npm/PACKAGING.md).
- [x] Port Maglev search to the optional Rust SDK and CLI. Replay provider fixtures and exercise the [search-to-download path](docs/search.md) against local sources.

See the [verification report](REPORT.md) for scope, evidence and remaining limitations.

## Remaining promotion gates

1. Repeat optimized paired trials on idle, matched hardware. Include TLS, congested networks and mixed queues. Investigate the remaining first-start cost on target volumes without weakening the storage barriers. Keep all results, investigate differences over 5% and attach the commands, toolchain and hardware.
2. Exercise large sparse payloads and 24-hour transfers with traffic shaping. Exercise physical handoff and proxy changes beyond the virtual interface test. Test real full volumes, removal, case folding, power loss and file delivery on every supported filesystem.
3. Check tracker, DHT, PEX and web-seed interoperability in controlled multi-host swarms. Reconcile historical seeding counters and benchmark verified fast resume before relying on it for large libraries.
4. Validate the app migration on disposable state. Port any required move, delivery, retry, secret storage and historical analytics behavior. See [platform decisions](docs/architecture/platforms.md) for Android ABI, iOS, Windows ARM64 and C/Swift tests.
5. Require green CI, independent review of material changes, tested rollback, redistributable notices and a compatibility review before proposing a stable release. Record the exact artifacts and obtain explicit approval before changing main or publishing.
