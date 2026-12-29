# Extraction roadmap

Use [Maglev 1.8 final](https://github.com/Kaos599/Maglev/releases/tag/v1.8), commit `de80a1dcf3865e2352f253a4783e006f95d6b5ea`. The integration target is dev. Work on feature branches. Promotion to main requires explicit approval. Keep release publication separate.

## Implementation record

- [x] Inventory the Rust driver, 123 JNI names, host policies, optional producers and developer boundary in [MIGRATION.md](MIGRATION.md).
- [x] Establish a GPL workspace and independent media and subtitle features in [#1](https://github.com/Kaos599/mgl-engine/pull/1).
- [x] Extract scheduling, rate, connectivity and storage planners with cross-language fixtures in [#2](https://github.com/Kaos599/mgl-engine/pull/2).
- [x] Isolate RSS, Atom and media detection in [#4](https://github.com/Kaos599/mgl-engine/pull/4).
- [x] Extract the HTTP manager and torrent fork, add portable adapters and document vendor differences in [#3](https://github.com/Kaos599/mgl-engine/pull/3).
- [x] Implement a durable queue, foreground worker, CLI, external consumer example, optional debrid clients and partial playback.
- [x] Port the formal suite and model worker ownership. Add platform matrices, dependency checks, controlled servers and peer fixtures.
- [x] Review queue and protocol behavior separately. Cover damaged requests, publication replay, concurrent controls, private discovery, piece repair and database write refusal.
- [x] Establish baseline harnesses and record raw results in [benchmarks](benchmarks/). Use the [parity matrix](PARITY.md) to distinguish implemented behavior from open verification.
- [x] Check a real 4,097 MiB transfer, two independent consumer resolutions, repeated network holds and three process kills. Record optimized CI comparisons.
- [x] Replace the worker’s timer-dependent completion path with directly awaited task results in [#5](https://github.com/Kaos599/mgl-engine/pull/5). Keep sampling for external commands and intermediate progress.

- [x] Reproduce file-size and descriptor exhaustion and correct HTTP checkpoint admission in [#6](https://github.com/Kaos599/mgl-engine/pull/6).

See the [verification report](REPORT.md) for scope, evidence and remaining limitations.

## Remaining promotion gates

1. Repeat optimized paired trials on idle, matched hardware. Include TLS, congested networks, mixed queues and persistent torrent restart. Keep all results, investigate differences over 5% and attach the commands, toolchain and hardware.
2. Exercise large sparse payloads and 24-hour transfers with traffic shaping. Vary network interfaces, route and proxy during transfer. Test real full volumes, removal, case folding, power loss and file delivery on every supported filesystem.
3. Check tracker, DHT, PEX and web-seed interoperability in controlled multi-host swarms. Add seed policy enforcement and benchmark verified fast resume before relying on it for large libraries.
4. Validate the app migration on disposable state. Port any required move, delivery, retry, secret storage and historical analytics behavior. See [platform decisions](docs/architecture/platforms.md) for Android ABI, iOS, Windows ARM64 and C/Swift tests.
5. Require green CI, independent review of material changes, tested rollback, redistributable notices and a compatibility review before proposing a stable release. Record the exact artifacts and obtain explicit approval before changing main or publishing.
