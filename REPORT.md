# MGL Engine extraction and verification report

**Disposition** — suitable for controlled standalone integration with trusted local storage. Keep production migration and promotion to main on hold. The engine can transfer files independently of the app. Device testing, sustained operation, external interoperability and first-start latency still require work.

The integrated engine is [4ee2b44](https://github.com/Kaos599/mgl-engine/commit/4ee2b44a715e75e08721dee9e01b0f1341ae4b1a). PRs #1 through #17 passed their applicable checks before merging into dev. PR #18 records the measurements and installation guidance. The source is [Maglev 1.8 final](https://github.com/Kaos599/Maglev/tree/de80a1dcf3865e2352f253a4783e006f95d6b5ea). The transfer revision is [7483394](https://github.com/Kaos599/mgl-engine/commit/7483394ca959d7e07204a920064e36c7c3625562). The scheduler follow-up is [dc7a126](https://github.com/Kaos599/mgl-engine/commit/dc7a12686153b617d88e0ae6fa8dd516dc13494f). HTTP admission under descriptor exhaustion was corrected in [7190a29](https://github.com/Kaos599/mgl-engine/commit/7190a290f86b999a3dff1b60ed038cc7104e62ae). All changes target dev. No changes were made to Maglev or main. No package or public release was published.

## 1. Implemented capabilities

| Component | Public behavior |
| --- | --- |
| mgl-engine | Typed requests, SQLite queue, per-output reservations, exclusive worker lock, earliest start and priority, per-slot and per-job rate budgets, offline holds, progress, events, snapshots, aggregate counters, structured errors, verification, recovery and graceful cancellation |
| mgl-http | HTTP(S), ranges, parallel segments and adaptive splitting, retry and fallback, redirects, cookies, authentication, proxy and headers, completion receipts, local no-replace publication, checkpoint validation, optional SHA-256, manager APIs for sign-in, links, HLS and DASH |
| mgl-torrent | Maglev’s modified rqbit, v1 magnets, hex hashes, local or remote torrent files, selection, priority, sequential preference, piece validation, restart from metadata, optional seeding ratio and time limits, peer controls, TCP, uTP, DHT, trackers, PEX and web-seed support |
| mgl-policy | Admission arithmetic, storage guard, scheduling and weekly windows, network holds, retry classification and rate calculations. The application supplies observations. |
| mgl-feeds and mgl-sniffer | RSS, Atom and torznab parsing, rule matching, episode selection, URL, MIME and observed media classification |
| mgl-streaming and mgl-debrid | Local range-based partial torrent playback and five provider clients with token and job state APIs |
| mgl-media | MP4 tags, lyrics, Ogg Opus, SRT and WebVTT cues and MP4 subtitle layout |
| mgl CLI | download, add, list, status, pause, resume, cancel, remove, verify, stats, config and run. Supports foreground watch, separate control processes, durable state, JSON, exit codes, initial peers and restricted discovery. |

Use the [README](README.md) for commands, [queue contract](docs/architecture/queue.md) for concurrency and schema guarantees and [example client](examples/sdk/src/main.rs) for integration. The HTTP manager retains some compatibility-oriented JSON interfaces. The queue exposes a smaller typed request surface.

## 2. Pull requests ranked by importance and risk

| Rank | PR | Impact and risk |
| ---: | --- | --- |
| 1 | [#3 Transfer drivers, durable worker, CLI and verification](https://github.com/Kaos599/mgl-engine/pull/3) | Critical scope, high integration risk. Includes upstream source, vendor changes, filesystem behavior and concurrency. Review protocol adapters, ownership and publication first. |
| 2 | [#13 Peer exchange and local discovery](https://github.com/Kaos599/mgl-engine/pull/13) | High impact and risk. Filters addresses before transmission, honors withdrawals and tests tracker, DHT, PEX and web seed behavior. |
| 3 | [#17 Torrent completion broadcasts](https://github.com/Kaos599/mgl-engine/pull/17) | High impact, medium concurrency risk. Registers the listener before checking state. Adds a deterministic timing regression and a Linux cross-client transfer job. |
| 4 | [#8 Bounded seeding](https://github.com/Kaos599/mgl-engine/pull/8) | High impact and risk. Changes job admission, automatic stopping and completion races. Review old-worker behavior and session-scoped counters. |
| 5 | [#2 Transfer policies](https://github.com/Kaos599/mgl-engine/pull/2) | High impact, medium risk. Host observations and unit conversions affect scheduling, storage and network use. |
| 6 | [#5 Worker completion latency](https://github.com/Kaos599/mgl-engine/pull/5) | High impact, medium concurrency risk. Waits on transfer tasks directly, preserves periodic progress checks and benchmarks against the PR base. |
| 7 | [#6 HTTP checkpoint admission](https://github.com/Kaos599/mgl-engine/pull/6) | High impact, narrow risk. A new standalone transfer must acquire a saved identity before starting network I/O. |
| 8 | [#12 Full volume and route change](https://github.com/Kaos599/mgl-engine/pull/12) | High impact, medium risk. Exposes storage causes to callers. Runs the worker unprivileged against a disposable filesystem and network. |
| 9 | [#16 Torrent startup](https://github.com/Kaos599/mgl-engine/pull/16) | Medium impact and risk. Changes bounded file reads and metainfo reuse, preserves sync barriers and adds release stage measurements. |
| 10 | [#9 Mobile and ARM64 builds](https://github.com/Kaos599/mgl-engine/pull/9) | High impact, medium risk. Separates Android routing, changes an Apple socket dependency and checks mobile binaries. |
| 11 | [#1 Workspace, media and subtitles](https://github.com/Kaos599/mgl-engine/pull/1) | Foundational, medium risk. Preserves GPL terms and extracts binary writers with byte-level tests. |
| 12 | [#4 Feed rules and media discovery](https://github.com/Kaos599/mgl-engine/pull/4) | Optional, medium risk. Classification and title matching can influence automatic additions. The caller retains policy control. |
| 13 | [#11 HTTP interoperability](https://github.com/Kaos599/mgl-engine/pull/11) | Medium impact, low risk. Exercises proxy and certificate scope with controlled origins. |
| 14 | [#10 Offline restart measurements](https://github.com/Kaos599/mgl-engine/pull/10) | Medium impact, low risk. Adds a direct fork control and repeats the full payload check without peers. |
| 15 | [#15 Independent consumer and peer labs](https://github.com/Kaos599/mgl-engine/pull/15) | Medium verification value, low operational risk. Adds optional external clients and a cross-client corruption and restart test. No runtime dependencies change. |
| 16 | [#7 Verification record](https://github.com/Kaos599/mgl-engine/pull/7) | Low operational risk. Records measurements, migration gates, platform findings and reproduction instructions. |
| 17 | [#14 Qualification update](https://github.com/Kaos599/mgl-engine/pull/14) | Low operational risk. Consolidates raw measurements, platform results, integration constraints and release gates. |
| 18 | [#18 Integration report](https://github.com/Kaos599/mgl-engine/pull/18) | Low operational risk. Pins a public Git dependency, records performance and compatibility evidence and reconciles the fork inventory. |

The media, policy and discovery PRs were merged into dev before the drivers. The transfer PR is large because it preserves original code, tests, formal models and vendor history together. Its commits separate the initial extraction from subsequent fixes. Future changes should keep protocol and workflow changes independently reviewable.

## 3. Parity with Maglev 1.8

[PARITY.md](PARITY.md) lists each implemented capability, evidence and gaps. [MIGRATION.md](MIGRATION.md) maps Rust, Kotlin, JNI and application code, including the 123 distinct native entry points. [The torrent inventory](docs/torrent-inventory.tsv) compares 168 file entries with the registry and tagged trees. The [iOS socket override](vendor/librqbit-dualstack-sockets/MGL_PATCH.md) records its separate registry source and patch. The [original ledger](vendor/librqbit/MAGLEV_PATCH.md) explains Maglev’s protocol patches.

Direct HTTP byte transfers retain the original state machine and range recovery. The adapter adds output reservations, a private stage, checksum verification and no-replace publication. The torrent library retains peer discovery, streaming, file controls and piece checks. The adapter uses verified metadata and a full recheck instead of trusting a stored bitfield. It corrects an extra piece hash at exact payload boundaries. Both protocols share the new queue. The queue does not import Android profile state or implement host-owned delivery and platform policy automatically.

## 4. Measured performance

The [first optimized run](https://github.com/Kaos599/mgl-engine/actions/runs/52521255787) used rustc 1.101.0 on separate Linux x86-64 runners. Each protocol’s baseline and MGL fixture ran on the same machine in alternating order. Compare columns within each row. These are local fixtures with no mobile services, background network or external swarm.

| Metric, median unless specified | Maglev 1.8 | MGL 2e22cba |
| --- | ---: | ---: |
| [HTTP](benchmarks/http/results/release-2e22cba.json), 12 pairs, 128 MiB, 4 segments, MiB/s | 235.05 | 235.21 |
| HTTP CPU per process, s | 0.1396 | 0.1388 |
| HTTP maximum resident memory, KiB | 34,252 | 34,252 |
| HTTP write blocks, 512 bytes | 262,224 | 262,224 |
| HTTP process to server body response, ms | 6.87 | 6.68 |
| [Torrent](benchmarks/torrent/release-2e22cba.json), 7 pairs, 64 MiB, TCP, MiB/s | 233.07 | 230.61 |
| Torrent initialization, ms | 0.584 | 1.777 |
| Torrent CPU including seed, s | 0.6104 | 0.6145 |
| Torrent maximum resident memory, KiB | 145,044 | 144,500 |
| Torrent write blocks, 512 bytes | 262,168 | 262,184 |

The HTTP comparison used an AMD EPYC 7763 and the torrent comparison an AMD EPYC 9V45. Median throughput differences were +0.07% and −1.05%. The release torrent startup gap of 1.193 ms exceeded 5%. MGL validates metadata and directory ownership, writes a resume record and syncs it. The baseline calls the underlying protocol directly. Removing unnecessary web-seed client construction reduced avoidable work. [Filesystem probes](benchmarks/torrent/sync.json) show sensitivity to sync latency on the development volume. They cannot assign the CI gap to any single operation. Retain the integrity checks and profile initialization separately before tuning.

Under build contention the [development HTTP trials](benchmarks/http/README.md) included median losses above 40%. Pausing builds reduced the loss to 7.95%, and a quiet, single-CPU comparison changed direction. A same-driver control varied by 10.81%. A separate [client-side first-byte trace](benchmarks/http/results/dev-probe.json) measured 3.468 versus 3.227 ms for the initial range probe under tracing. This is distinct from the server timestamp above. No speedup is claimed.

The [repeat at 7483394](https://github.com/Kaos599/mgl-engine/actions/runs/52522399038) includes the storage lease. On an EPYC 9V74, [HTTP](benchmarks/http/results/release-7483394.json) measured 126.80 versus 126.20 MiB/s (−0.47%). On an EPYC 9V45, [torrent](benchmarks/torrent/release-7483394.json) measured 227.73 versus 227.47 MiB/s (−0.12%). Torrent startup was 0.641 versus 1.824 ms, a repeatable 1.183 ms overhead. The two torrent binaries measured 10,774,336 and 11,009,712 bytes. Both optimized comparisons fall within 5% for throughput. They do not establish startup or general production parity.

### Queue and CLI

The two CI runs used different runners. Each queue contained 10,000 entries. The CLI tests used 16 MiB and seven trials per binary. Both recovery tests used two forced exits.

| Measurement | [2e22cba](benchmarks/linux/2e22cba-resources.json) | [7483394](benchmarks/linux/7483394-resources.json) |
| --- | ---: | ---: |
| Enqueue 10,000 jobs | 10.875 s | 11.062 s |
| Read all rows | 14.255 ms | 7.503 ms |
| Reopen and read statistics | 12.846 ms | 8.197 ms |
| Pause all, mean without a receiver | 7.987 s | 8.698 s |
| Pause all, mean with a receiver | 8.264 s | 8.656 s |
| CLI elapsed, median | 141.5 ms | 272.6 ms |
| CLI CPU, median | 70 ms | 35 ms |
| CLI write bytes, median | 16,932,864 | 16,990,208 |
| [First recovery](benchmarks/linux/2e22cba-recovery.json) and [repeat](benchmarks/linux/7483394-recovery.json) | 137 ms | 283 ms |
| Stripped executable | 14,961,536 bytes | 15,004,032 bytes |

The [first queue](benchmarks/linux/2e22cba-queue.json) and [second queue](benchmarks/linux/7483394-queue.json) show relative observer costs of +3.5% and −0.5%, within the spread of the durable writes. The first run sampled procfs and the second used wait4. The latter can include memory inherited from the benchmark launcher. The change in measurement method prevents direct RSS comparison. The CLI double-interval latency led to a separate controlled test and fix. Completion now wakes the worker immediately. A paused-clock test confirms that an immediately rejected job settles before the next 125 ms sample.

The [worker comparison](https://github.com/Kaos599/mgl-engine/actions/runs/52524023941) built both revisions on the same Intel Xeon 6973P-C Linux runner with rustc 1.101.0. Twelve alternating 16 MiB trials used one fixture and the same instrumentation. [Raw observations](benchmarks/linux/dc7a126-latency.json) show a 39.2% drop in median elapsed time. This measures the standalone CLI improvement over the earlier MGL worker. It does not represent a protocol throughput improvement over Maglev.

| Metric | MGL 48a7105 | MGL dc7a126 |
| --- | ---: | ---: |
| CLI elapsed, median | 285.95 ms | 173.73 ms |
| End-to-end rate, median | 55.95 MiB/s | 92.10 MiB/s |
| CPU time, median | 43.78 ms | 43.05 ms |
| Sampled peak RSS, median | 18,606 KiB | 18,892 KiB |
| Physical read / write bytes, median | 0 / 16,990,208 | 0 / 16,990,208 |
| Idle process CPU including startup and exit | 5.18 ms in 3.06 s | 5.42 ms in 3.06 s |
| Idle peak RSS | 8,944 KiB | 8,652 KiB |
| Stripped binary | 15,004,032 bytes | 14,996,352 bytes |

The measured post-change recovery after two process kills was 150.7 ms. Zero block reads reflect cached data on these runs. The idle observations include startup and termination. Use longer idle intervals for battery or steady-state projections. The later HTTP admission error change has separate correctness coverage and is outside this performance sample.

### First startup versus restart

The [three-way qualification run](https://github.com/Kaos599/mgl-engine/actions/runs/52528295400) measured [nine rotating rounds](benchmarks/torrent/release-ae309ee.json) at ae309ee with rustc 1.101.0 on Linux x86-64, AMD EPYC 9V74. Each process transferred 64 MiB over TCP, checked the bytes, stopped the seed, reopened the same receiver without discovery and checked the bytes again. Restart uses a warm filesystem. Resource figures cover both sessions.

| Median | Maglev protocol | Extracted fork | MGL adapter |
| --- | ---: | ---: | ---: |
| New receiver initialization, ms | 0.575 | 0.539 | 1.722 |
| Verified rate, MiB/s | 194.88 | 195.44 | 194.24 |
| Restart initialization, ms | 47.318 | 48.094 | 47.855 |
| Restart through verification, ms | 47.321 | 48.097 | 47.856 |
| CPU, s | 0.842 | 0.822 | 0.835 |
| Peak RSS, KiB | 144,712 | 144,872 | 145,192 |
| Output blocks | 262,168 | 262,168 | 262,184 |
| Stripped fixture bytes | 10,773,248 | 10,766,864 | 11,015,792 |

The direct fork control narrows the repeatable first-start regression to the adapter path. Its fresh initialization adds 1.147 ms over the tagged protocol and 1.183 ms over the extracted fork. The adapter saves durable metadata before writing payloads. The comparison cannot apportion that delay among locking, metadata validation and storage barriers. A full recheck on restart differed by 1.13% from the tagged protocol. Initial throughput differed by −0.32%. A file recheck cannot establish the speed of trusting a prior bitfield.

The accompanying [12 HTTP pairs](benchmarks/http/results/release-ae309ee.json) on an EPYC 9V45 used four segments and 128 MiB. Maglev and MGL measured 127.39 and 127.13 MiB/s (−0.20%), CPU 101.4 and 100.4 ms, response start 6.04 and 5.70 ms, and identical 34,324 KiB peak RSS and 262,224 output blocks. The [queue run](benchmarks/linux/ae309ee-queue.json) enqueued 10,000 jobs in 10.800 s, listed them in 10.235 ms and reopened for statistics in 11.105 ms. Mean pause passes took 7.916 s without and 7.881 s with a subscriber. The [candidate](benchmarks/linux/ae309ee-resources.json) took 162.1 ms for the median CLI trial and [292.7 ms](benchmarks/linux/ae309ee-recovery.json) after two process kills.

A separate [seeding change comparison](https://github.com/Kaos599/mgl-engine/actions/runs/52527817075) on an EPYC 7763 used [12 paired CLI trials](benchmarks/linux/3183aed-latency.json) against abf13be. The HTTP workload took 59.36 versus 59.47 ms. The stripped CLI grew from 14,996,352 to 15,029,888 bytes. [Recovery after two kills](benchmarks/linux/3183aed-recovery.json) took 51.7 ms. This tests for unrelated HTTP regressions. The protocol measurements precede the later PEX and storage fixes. Do not extrapolate them to all builds, networks or hardware.

### Combined Linux executable

The [earlier local optimized executable](benchmarks/linux/5aac934-release.json) was built with `cargo build --locked --offline --release -j3 -p mgl-cli` on Linux x86-64, rustc 1.101.0, AMD EPYC 9V74. Its 14,975,224 bytes include both protocols. It passed the separate-process magnet and seed-limit tests, verified 16 MiB after three forced exits in 302 ms and passed the proxy, file-size and descriptor checks. This build used the same Rust sources, dependencies and settings as 05be8e4, before the changes in PRs #16 and #17.

Two seven-trial runs of the same binary on the shared development host measured median elapsed times of 211.3 and 197.6 ms for 16 MiB. That 6.5% difference occurred without a code or configuration change. The first run ranged from 149 to 556 ms. Three-second idle samples also varied substantially, including process startup and shutdown. A separate 60-second empty-worker run sampled 65 user and 16 system ticks at 100 Hz, about 1.35% of one CPU. An eight-second syscall sample showed wait operations and SQLite locking consistent with the worker’s 500 ms polling interval. These local observations are unsuitable as a release comparison against hosted runners.

### Startup measurements after reusing torrent metadata

[PR #16](https://github.com/Kaos599/mgl-engine/pull/16) moved each bounded local read to one blocking task and reused the decoded metadata for file checks and magnet web seeds. Both paths still validate files and publish the resume record before any payload write. The [Linux release run](https://github.com/Kaos599/mgl-engine/actions/runs/52539297109) at 6f2e9db used rustc 1.101.0.

The [storage probe](benchmarks/torrent/stages-6f2e9db.json) alternated 12 pairs per layout on an AMD EPYC 9V45. It compared the earlier read and repeated decode with the updated operations within the same executable. Each sample created a new output directory, saved the resume record and loaded it back. Reads were warm. The layouts describe hypothetical payload lengths of 64 MiB and 16 GiB. Only metadata was read or written.

| Median, µs | 5,199 bytes before | 5,199 bytes after | 1,310,805 bytes before | 1,310,805 bytes after |
| --- | ---: | ---: | ---: | ---: |
| Create directory and lock | 43.55 | 45.24 | 70.27 | 67.16 |
| Read | 182.98 | 19.98 | 500.55 | 69.09 |
| Decode and validate | 12.73 | 10.19 | 1,224.29 | 618.35 |
| Save and sync | 531.68 | 492.06 | 12,361.42 | 13,337.85 |
| Total measured stages | 766.38 | 577.96 | 14,151.79 | 14,119.57 |

The smaller record took 24.6% less time overall. The 16 GiB layout improved by only 0.23% because the unchanged save path ran 7.9% slower in the updated group. Save and sync accounted for a median 87% and 95% of the two updated workloads. Timing the stages independently explains why eliminating duplicate work has limited impact when writes dominate. Stage medians need not add to the median total.

The [separate peer test](benchmarks/torrent/release-6f2e9db.json) used nine rotating rounds of verified 64 MiB TCP transfers on the same runner. The extracted protocol and adapter both completed within 1% of Maglev for throughput and verified restart. Fresh initialization through the adapter took 0.816 ms longer than the baseline. The storage probe excludes session creation, peer discovery and the protocol’s piece checks. Its results cannot apportion all of the end-to-end gap.

| Median | Maglev 1.8 | Extracted protocol | MGL adapter |
| --- | ---: | ---: | ---: |
| Fresh initialization, ms | 0.438 | 0.452 | 1.254 |
| Verified transfer, MiB/s | 260.94 | 261.32 | 261.80 |
| Restart through verification, ms | 36.020 | 36.140 | 36.086 |
| CPU including seed, s | 0.593 | 0.586 | 0.577 |
| Peak RSS, KiB | 143,312 | 143,552 | 143,744 |
| Stripped fixture bytes | 10,773,248 | 10,767,240 | 11,010,856 |

The [HTTP comparison](benchmarks/http/results/release-6f2e9db.json) on an EPYC 7763 showed a 20.25% difference in pooled medians over 12 pairs of four-segment 128 MiB transfers. The raw samples formed two distinct groups. Splitting by execution order after the warm-up produced the following results.

| HTTP throughput, MiB/s | Maglev 1.8 | MGL |
| --- | ---: | ---: |
| Median of all trials | 536.12 | 644.68 |
| Median when first in a pair | 644.75 | 646.66 |
| Median when second in a pair | 533.29 | 539.41 |
| Total bytes divided by total timed seconds | 577.01 | 595.60 |

The order-matched differences were +0.30% and +1.15%. Total rate differed by +3.22%. The pooled median is sensitive to the split between fast and slow runs. This experiment supports similar throughput without establishing a 20% speedup. Median process CPU was 174.15 versus 175.61 ms, response start was 6.56 versus 6.35 ms, and both used 34,404 KiB peak RSS and 262,224 write blocks.

On the separate [candidate runner](benchmarks/linux/6f2e9db-resources.json), seven 16 MiB CLI trials took a median 93.78 ms and 39.62 ms of CPU. The binary occupied 15,008,128 bytes. [Recovery](benchmarks/linux/6f2e9db-recovery.json) took 109.16 ms after two kills. The [10,000-job queue](benchmarks/linux/6f2e9db-queue.json) took 8.164 s to populate, 9.727 ms to list and 10.746 ms to reopen and query. These measurements precede the completion notification correction in PR #17.

## 5. Platform compatibility

See [the original integrated portability matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882) and [host requirements](docs/architecture/platforms.md). Desktop coverage consists of native binaries, queue tests, torrent fixtures and standalone HTTP. Linux additionally runs the imported HTTP suite. The full black-box HTTP process lab runs on Linux x86-64.

| Target | Evidence | Remaining boundary |
| --- | --- | --- |
| Linux x86-64 | Local builds and native CI | Service integration, physical interface changes and power loss |
| Linux ARM64 | Native CI | Actual target storage and network environment |
| macOS ARM64 | Native CI | App sandbox, signing and deployment |
| macOS x86-64 | Native CI | Long-path and filesystem alias testing |
| Windows x86-64 | Native CI | ACL policy, reparse points, removable storage and directory durability |
| Android ARM64, ARMv7 | API 24 linked CLIs with and without Android routing, [ARM64](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370592) and [ARMv7](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370786) ELF inspection | ARM device tests, older kernels and application process restrictions |
| Android x86-64 | API 24 binaries on [API 34 emulator](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370574), 25 cases plus CLI recovery | Shell UID, no APK or JNI bridge |
| Windows ARM64 | [Linked MSVC CLI](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370655) | Native ARM64 execution |
| iOS ARM64 | [Apple SDK library build](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370553) with the socket override | App linkage, signing, suspension behavior and device execution |

## 6. Binary and dependency comparison

The first [optimized Linux CLI](benchmarks/linux/2e22cba-resources.json) was 14,961,536 bytes. There is no equivalent standalone Maglev CLI. The optimized TCP torrent fixtures were 10,774,336 bytes for Maglev and 10,979,736 bytes for MGL (+1.91%). The HTTP measurement uses a single executable containing both drivers. An APK or JNI shared object is not a valid direct CLI size baseline.

| Linux x86-64 normal dependency tree, including root | Unique entries |
| --- | ---: |
| Maglev v1.8 native core, default features | 293 |
| MGL HTTP only | 120 |
| MGL torrent only | 268 |
| MGL combined | 269 |
| MGL CLI | 284 |

Count the unique rows from `cargo tree --locked --edges normal --prefix none` after removing duplicate markers. The workspace lockfiles count 392 packages for the original core and 403 for MGL across broader optional, target and test graphs. Locked packages and linked dependencies measure different things. Minimal trees exclude unrelated extensions. The source’s JNI facade is absent. Restricting DHT timestamps to UTC also removes a transitive Android system-properties dependency from the normal Android graphs. Consumers need root-level Cargo overrides for Android TLS and iOS socket binding.

## 7. Reliability and review

The initial qualification below covers the first seven PRs. The follow-up results include the additional tests and policy changes in PRs 8–13.

| Exercise | Evidence and scope |
| --- | --- |
| External Rust integration | [Checks](https://github.com/Kaos599/mgl-engine/actions/runs/52522399088) builds a new Cargo application outside the workspace. A second local test consumed commit 271b3e4 through a Git dependency using its own lockfile and verified 77,824 bytes from a controlled server. |
| Independent features | HTTP only, torrent only and combined HTTP, torrent, HLS, DASH and media jobs. Workspace Clippy covers all features. The SDK gate checks formatting and dependency separation. |
| Queue and CLI | 13 initial Linux queue tests including command interleavings, unsupported protocols, malformed rows, corrupt headers, SQLite full, path ownership, invalid timestamps and two-client updates. The magnet CLI regression submits, drains and verifies using three separate processes. |
| HTTP | 1,133 unit cases and six public adapter cases passed on both Linux architectures. Imported state-machine, server, authentication, range, stream and storage cases plus public adapter tests. Fixtures cover stale validators, interruption, refusal, short responses, publication replay and injected directory sync errors. |
| Torrent | 21 Linux unit tests and six peer tests. Real loopback transfer over TCP and uTP, magnet metadata, peer loss, selection, offline verification, corrupted pieces and repair. The shutdown regression keeps a resize blocked beyond 1.3 seconds. |
| Other modules | 75 policy tests, 80 media tests, a separate 14-test subtitle-only run, six feed tests, four classifier tests, 122 debrid tests and 13 streaming tests. Overlapping feature runs are not additive. |
| Formal | [Clean model run](https://github.com/Kaos599/mgl-engine/actions/runs/52517144826) and [current run](https://github.com/Kaos599/mgl-engine/actions/runs/52522399105). 223 configurations met expectations, comprising 92 positive designs and 131 specified counterexamples. These are bounded model results. |
| Failure recovery | [Three process kills](benchmarks/linux/7483394-local-recovery.json) on the development CLI, followed by a verified 16 MiB completion in 1.002 s after restart. The lab rejects a second worker, wrong checksums, post-download corruption and output replacement. It also checks read-only database behavior when unprivileged. |

The [4,097 MiB test](benchmarks/linux/7483394-large.json) transferred 4,296,015,872 bytes across the 32-bit boundary in four ranges. The development CLI verified SHA-256 before publication and again in a separate process. Download and initial verification took 205.18 s. The separate verification took 123.63 s. See the [reproduction procedure](benchmarks/linux/large-file.md). The [four-minute worker run](benchmarks/linux/7483394-local-soak.json) completed 93 cycles of policy interruption and recovery in 240.55 s. It produced 47 byte-checked files and 46 cancellations, with no leftover stages or retained jobs after removal.

A separate Linux test constrained the worker to 12 open file descriptors. A system call trace confirmed that the driver could open SQLite but received EMFILE creating its HTTP metadata snapshot. The [original error](benchmarks/linux/dc7a126-limits-before.json) incorrectly described queue corruption. The [fixed run](benchmarks/linux/7190a29-limits.json) reported STORAGE_UNAVAILABLE and issued no request. A child with a 4 MiB file-size limit exited on SIGXFSZ. Neither left a partial publication. Both completed and verified all 16 MiB after the limits were removed.

The adversarial review was performed by a separate agent. It covered request integrity, private discovery, tracker identity, padding, checksums, concurrency, shutdown, storage ownership and crash windows. Fixes include transactionally updating settings, validating requests against reservations, preventing aliases on common case-insensitive platforms, clearing stale stages on recovery, rejecting invalid padding-only verification, retaining the output lock through live torrent writes, and syncing publication receipts and directories on Unix. A follow-up review found the three high-priority concurrency and ownership cases addressed. No known critical or high-severity issue from that review remains open. This is a scoped code review with regression tests.

The [scheduler matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52524023750) and [HTTP admission checks](https://github.com/Kaos599/mgl-engine/pull/6/checks) cover the follow-ups. The latter adds one unit regression to the 1,133-case HTTP suite.

The test investigation also found several assumptions about machine timing. Tests now coordinate request order with notifications and fixtures with explicit range boundaries. The local HTTP binary built before the kept-link fix passed 1,132 of 1,133 cases. Its remaining failure came from a competing pasted link arriving after the simulated slow probe had finished. The replacement fixture holds that probe until explicitly released. Both [Linux x86-64](https://github.com/Kaos599/mgl-engine/actions/runs/52522399108/job/162495016148) and [ARM64](https://github.com/Kaos599/mgl-engine/actions/runs/52522399108/job/162495016147) then passed all 1,133 cases and six adapter tests.

### Follow-up qualification

- The [combined development build](benchmarks/linux/5aac934-combined.json) used Git tree `5aac93428c2f4bb97db777387aaa9e9c1c30a500` with the implementation changes through #13, rustc 1.101.0 and Linux x86-64. A fresh external Cargo project resolved that build via a local Git dependency and its own lockfile, then verified 77,824 bytes. The CLI recovered 16 MiB after three forced exits, recovered after both file-size and descriptor limits, passed the HTTP proxy lab and completed eight additional policy cycles. All four worker and 17 private-discovery model configurations reproduced their specified outcomes.
- A [905.1-second local worker run](benchmarks/linux/abf13be-soak.json) at abf13be completed 307 policy cycles and 768 requests, producing 154 verified completions and 153 cancellations. The development CLI ran with `python3 scripts/soak.py <binary> --seconds 900`. The checks cover queue cleanup and stage removal.
- The [Linux full-volume job](https://github.com/Kaos599/mgl-engine/actions/runs/52529687236/job/162519646414) initially exposed an unhelpful `paused` error. The corrected adapter reported `DISK_FULL` with 524,288 bytes recorded, withheld publication, resumed after storage was restored and verified [16 MiB](benchmarks/linux/83a9545-faults.json). A second transfer crossed two virtual Ethernet interfaces under an explicit offline hold. The origin saw two source addresses. Transparent failover and physical radio changes remain separate.
- The combined local run, [Linux x86-64](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370669) and [Linux ARM64](https://github.com/Kaos599/mgl-engine/actions/runs/52533395882/job/162532370704) each passed 1,136 HTTP unit tests with all features enabled plus six adapter tests. The HTTP lab observed 12 proxy requests, three conditional ranges and four direct requests. The CLI rejected an unknown issuer through CONNECT. A separate driver test accepted a temporary issuer scoped to one client, rejected the wrong host and confirmed that a new default client still rejected the issuer.
- The updated queue and CLI suite covers 15 engine tests and two CLI integrations. The updated torrent suite covers 25 unit tests, seven loopback cases, restricted and public HTTP trackers, UDP DHT bootstrap and announcement, BEP 10/11 negotiation and a BEP 19 transfer. The web seed test uses a low-level client confined to one HTTP fixture. The public adapter rejects both HTTP and HTTPS loopback seeds.
- Review found two seeding races. Legacy workers now skip bounded jobs, and worker shutdown after a successful seed stop preserves completion. Tests also reproduced dropped-peer connections and disabled extension sends against the old fork. Corrections cover filtering before encoding, incremental extension updates, withdrawals, duplicate senders and re-enablement. A follow-up review verified re-enabling PEX, rejecting withdrawn metadata IDs and filtering shared carrier addresses. The DHT fixture also handles routing-maintenance pings that can arrive during bootstrap. Full-volume and peer-discovery follow-ups use deterministic fixtures. They do not establish behavior on arbitrary networks.

### Independent consumers and recovery with libtorrent

The [test guide](scripts/consumer_lab/README.md) and [raw results](benchmarks/linux/05be8e4-consumers.json) cover independent local Git consumers of 05be8e4 on Linux x86-64. All three used new Cargo roots and lockfiles without inherited patches. The direct HTTP and HTTP-only queue clients each matched 16,777,317 bytes from a Python origin after one probe and four contiguous requests. Only the queue client needed SQLite. Neither included the torrent stack. The torrent-only queue client received 1,048,913 bytes across 17 pieces from a local TCP seed. It verified the payload offline after reopening, detected a byte change without modifying the file and verified the restored data.

Three separate trials paired the optimized CLI with libtorrent-rasterbar 2.0.16. Each killed the worker during an 8,388,721-byte magnet download and removed the original seed. The fixture counted intact pieces on disk, damaged one 128 KiB piece and restarted the worker. The replacement supplied exactly the missing and damaged bytes in each trial. The recovered worker then served the whole payload to a third libtorrent session with both source torrents removed. The receiver matched every byte. MGL stopped at the configured 1:1 ratio and passed offline verification.

These results cover process restart with an alternate seed on one host. They leave live peer handoff and physical power loss open. After the repository became public, GitHub ran the previously blocked [dev checks](https://github.com/Kaos599/mgl-engine/actions/runs/52534922822), [report checks](https://github.com/Kaos599/mgl-engine/actions/runs/52537600223), [consumer checks](https://github.com/Kaos599/mgl-engine/actions/runs/52537394994) and [platform matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52537395035). All four runs passed. The original client experiments used local Git URLs.

A separate Rust 2021 application resolved all three MGL packages from the public HTTPS Git URL at 05be8e4 with no GitHub credentials, inherited Git configuration, workspace patches, existing lockfile or Git cache. It reused the Cargo registry cache and host HTTPS proxy. It requested only the HTTP feature, closed and reopened the queue before processing and again before verification. The loopback origin and client agreed on all 16,777,317 bytes after a probe and four contiguous ranges. The HTTPS fetch tested access to the public repository. The payload came from a local HTTP server. A new anonymous HTTPS resolution also pinned the three MGL packages at 4ee2b44, the revision in the README.

### Completion and integration checks

A review of the startup path found a separate race in the original waiters. A final piece could arrive after the state read and before creation of the notification future. A direct caller could then wait indefinitely. The updated implementation subscribes before reading managed or live state. The [deterministic regression](crates/mgl-torrent/tests/notify.rs) reproduced the missing broadcast with the old ordering. It passed with the new ordering, including a check that a later waiter still waits for the next broadcast.

The [startup matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52539297039) and [notification matrix](https://github.com/Kaos599/mgl-engine/actions/runs/52540191950) repeated the platform checks. The latter ran the independent libtorrent repair and ratio test on [Linux x86-64](https://github.com/Kaos599/mgl-engine/actions/runs/52540191950/job/162555707460) with CPython 3.12 and a hash-pinned wheel. These runs covered each feature branch. The [post-merge checks](https://github.com/Kaos599/mgl-engine/actions/runs/52541915425) passed on 4ee2b44. Its entire Git tree matched the local merge used for the combined Linux torrent suite.

The combined Linux x86-64 suite passed 27 torrent unit tests and 15 integration tests. The separate timing probe is opt-in. The worker, torrent and private-discovery TLC suites reproduced all 31 expected outcomes. These models check specified state transitions. The notification ordering is covered by the deterministic Rust regression.

The [optimized Linux CLI](benchmarks/linux/4ee2b44-verification.json) weighed 14,958,072 bytes. The local build tree contained the same workspace manifests, lockfile, vendor tree and production Rust code as 4ee2b44. Two runs each verified a 16 MiB HTTP transfer after three worker kills, recovered after file size and descriptor exhaustion, checked proxy and TLS behavior, completed the libtorrent repair and upload test and exercised eight hold cycles. Each of the two replacement seeds sent exactly the missing and damaged bytes.

The first three-kill recovery took 2.029 seconds, compared with 0.302 seconds in an earlier run. To investigate, the two binaries repeated the same scenario in six alternating pairs during a separate client build. All 12 payloads verified. The older binary ranged from 0.204 to 2.040 seconds with a 0.899-second median. The updated binary ranged from 0.253 to 0.854 seconds with a 0.531-second median. The slowdown did not repeat under paired conditions. Shared storage and build activity limit the usefulness of the absolute times.

## 8. Open limitations

- Fresh initialization retained 0.816 ms of overhead in the latest paired run. Preserve durable resume publication when testing further optimizations. No long-term performance or WAN parity claim is supported.
- Network holds are asynchronous. A host must supply metering, route and battery observations. Use OS policy for hard network isolation. The host supplies Android network handles. Seed limits apply per transfer invocation, so pause, configuration changes and restart can reset accounting. Host retry jobs and global statistics history remain separate.
- Extend the isolated tracker, PEX and DHT fixtures to multi-host networks and test external HTTPS web seeds, proxy chains and live providers. Current coverage combines extracted code and local fixtures. No public swarm or paid provider account was needed.
- SQLite and torrent metadata can contain plaintext credentials. Use a private local account and [data-handling guidance](SECURITY.md). No shared state on network drives. Short-name aliases, external writers, case-insensitive Linux and Android volumes and physical hot removal require further deployment checks.
- SQLite full and injected I/O errors do not establish hardware power-loss durability on separate volumes. Windows directory sync is best effort. Recheck files after unexpected power loss. A stalled filesystem can delay shutdown.
- Validate actual hardware exhaustion, larger libraries and multi-day runs. The 24-hour lab is available. A full uninterrupted 24-hour qualification has not been completed.
- Optional support stops at the boundaries in [PARITY.md](PARITY.md). Browser, UI, AI, ads and news are deliberately outside the project. The link resolver is coupled to HTTP internals even when its dedicated public re-export is disabled.

## 9. Android migration readiness

The emulator executed seven standalone HTTP cases, eleven queue cases and seven torrent cases, including actual TCP and uTP peers. A separate CLI process observed progress, rejected another worker, paused and resumed in a new process and verified the SHA-256 of 16 MiB against an independent device checksum. The lab ran under the shell UID on private temporary storage. All three ABI builds linked both routing configurations. The portable executables excluded libandroid and passed ELF checks. The 64-bit binaries passed a 16 KiB segment-alignment check. Neither the routing feature nor a 16 KiB device was exercised at runtime.

The core is ready for a service-adapter prototype using private paths and a disposable profile. The existing app cannot load the rlib directly. Build a cdylib, supply a versioned JNI boundary and maintain the reviewed TLS override in the consuming Cargo root. Reconcile the 123 existing calls with the required app features. Implement foreground lifetime, startup holds, SAF, receipts, secrets, notifications, permission changes and backup handling in the host. Verify process death during final delivery, older ARMv7 devices and 16 KiB page devices before rollout. Keep a rollback copy and avoid opening live Maglev state.

## 10. Desktop application readiness

The Rust API and CLI can support a controlled desktop pilot with a private state directory and trusted local destinations. Start one worker, subscribe using a clone of its handle, reload after lag and await shutdown. Provide secret storage and restrict access to network-capable inputs. Exercise native paths, sleep/resume, removable disks and upgrades with real users’ filesystem policies before general distribution. C and Swift bindings remain [design investigations](docs/architecture/platforms.md). No stable ABI or signed installer is provided.

## 11. Integration and release sequence

1. Pin the reviewed dev revision, exercise the [example client](examples/sdk/src/main.rs) with synthetic inputs, and verify CLI recovery and rollback on a disposable profile.
2. Pilot on desktop with bounded queues and supported volumes. Collect startup, throughput, verification latency, cancellation and disk error data without storing secret URLs in logs.
3. Finish the [promotion gates](ROADMAP.md) with dedicated performance runners, long fault runs and controlled multi-host interoperability. Re-review any changes to persistence, authentication or ownership.
4. Bring up the Android service and validate device behavior independently. Only then test migration from copies of existing state.
5. Review licences, notices, semver and upgrade contracts. Use the candidate workflow to build, test, checksum and retain workflow artifacts. Artifacts in a public repository may be downloaded by readers. Keep private inputs and credentials out of them. Request explicit approval for main. Publishing a release or package requires separate authorization.
