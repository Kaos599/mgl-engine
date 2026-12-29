# Capability parity with Maglev v1.8

Baseline [de80a1d](https://github.com/Kaos599/Maglev/tree/de80a1dcf3865e2352f253a4783e006f95d6b5ea). The comparison is at the capability level. Ported code, fixture coverage and operational parity are separate claims.

| Area | MGL implementation and evidence | Remaining verification or difference |
| --- | --- | --- |
| Direct HTTP, HTTPS, HTTP/2 fallback | Extracted client, probe, redirect and retry machinery, ALPN and wire fixtures | Public CDN behavior and real mobile TLS on old devices |
| Parallelism and integrity | Segments, adaptive tail sharing, validators, response-body comparison, sidecars, no-replace publication and optional SHA-256 | Release loopback trials cover four segments. WAN performance and removable storage need longer runs |
| Pause, resume and cancellation | Driver checkpointing and queue intent. CLI crash lab and publication replay test | Partial files are private. Android profile import and SAF delivery are separate projects |
| Credentials, cookies, headers, proxy | Direct headers, URL authentication, redirect scoping, proxy and manager-level sign-in APIs | Local proxy, CONNECT rejection, trusted HTTPS and wrong-host tests. Host vault, app cookie sync and external proxies remain separate |
| Storage failures | Reserve/admission planner, file identity, flush barriers, transaction rollback and failure injection | A full tmpfs and recovery passed. Physical removal, power failure and multi-day endurance need separate validation |
| Network and scheduling | Host policy functions, persistent offline hold, priority and earliest start, rate budgets | Host supplies VPN, metering and schedule observations. Linux route change verified under an offline hold. Optional Android HTTP socket binding needs a host handle |
| Torrent input and discovery | Patched rqbit, local files, magnets, public HTTPS sources, private flags, DHT, PEX, trackers, web seeds | Local TCP, uTP, tracker, DHT, PEX and HTTP web seed tests. Live multi-host and external HTTPS seed behavior remain unverified |
| Pieces, recovery and seeding | Selection, order, sequential mode, piece checks, persistent metadata, recheck on restart, seed mode, ratio/time limits and handle access | [Independent peer trials](benchmarks/linux/05be8e4-consumers.json) verified restart with one damaged piece, a replacement seed and a fresh receiver. The [metadata probe](benchmarks/torrent/README.md#local-metadata-stages) separates read and validation from durable saving. Full recheck replaces fast resume in the adapter. Seed counters restart per transfer invocation. No profile import |
| Peer management and streaming | Typed settings, low-level live handles, optional range server and streaming reader | No Android player integration. Peer diagnostics differ from the application facade |
| Queue, API and CLI | SQLite queue, OS lock, priority, scheduling, subscriptions, errors, counters, graceful stop, required commands, JSON | Snapshot counts and per-session uploads, no durable analytics. Event delivery is local to engine clones |
| HLS, DASH, share links | Optional readers, stream planning and transfer via the original manager. HTTP includes provider resolution | No command line stream picker, host muxer or universal video-site extraction. Link resolution shares driver code |
| Terminal client | Native [Ratatui terminal](docs/terminal.md), confirmed batches, source selection, preferences, media classification and transfer controls. Shares the Rust queue and selection checks. | Desktop build. [Unix PTY and headless rendering coverage](docs/validation.md). [Desktop jobs](.github/workflows/desktop.yml) check installed packages and exercise Windows ConPTY. Manual testing on physical machines is separate. |
| Indexer search | 46 v1.8 providers and custom Torznab, recorded parser replays, concurrent status updates, privacy-aware deduplication, filters, deferred resolution and local CLI transfers | Static catalog. No browser challenges or app history. Provider uptime and live page compatibility vary. Name sort uses Unicode lowercase ordering. |
| Feeds and media detection | Rust ports of RSS/Atom selection, episode dedupe, URL and response classifiers | Callers schedule polls, record seen items and supply observed responses |
| Debrid | Five service clients, token APIs, state transitions and recorded-response tests | No account-backed certification, persistent poller or automatic queue handoff |
| Media and subtitles | MP4 metadata, Ogg Opus, lyrics, SRT/WebVTT and sample layout | No platform codecs, LAME conversion, native muxing or caption service |
| Consumers and applications | Rust workspace, fresh path and Git consumers including isolated direct HTTP and single-protocol queue clients, native desktop CI, API 34 x86-64 emulator and cross-builds | C and Swift bindings investigated only. Android requires a new service adapter. UI, browser, AI, ads and news surfaces are excluded |

The [completion notification regression](crates/mgl-torrent/tests/notify.rs) covers a final-piece broadcast between the state read and the first poll.

See [MIGRATION.md](MIGRATION.md) for file ownership, [the queue contract](docs/architecture/queue.md) for lifecycle details, [host integration](docs/architecture/platforms.md) for deployment requirements and [the report](REPORT.md) for measured results.
