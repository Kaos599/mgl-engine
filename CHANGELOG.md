# Changelog

## Unreleased

- Updated the desktop terminal with compact shortcuts, F2 for provider review, preserved search drafts and clearer cancellation and media prompts. Added platform packaging checks, source archives and runtime license notices.

- Added CLI alias discovery, explicit terminal indexer clearing, and a [validation matrix](docs/validation.md). Fixed late search results after filter changes and panic on closed output pipes.

- Renamed the executable to `maglev`. Added a native Ratatui terminal, persisted preferences, media classification, JSON command discovery and platform-specific npm and Bun packaging.
- Added optional indexer search, Jackett and Prowlarr support, and CLI selection for torrent and direct-file downloads.
- Replaced the unmaintained chrono dependency in search and DHT timestamp handling. Existing RFC 3339 peer records remain readable.
- Consolidated bounded torrent metadata reads and reused decoded fields during transfer admission. Recorded release timings for local file stages and full transfers.
- Fixed a race that could leave a torrent waiter asleep after the last piece completed. Added a Linux cross-client recovery check with a pinned libtorrent wheel.
- Extracted Maglev v1.8 HTTP, BitTorrent, media and scheduler components into portable Rust crates.
- Added an asynchronous job API, SQLite queue, structured events, exclusive foreground worker and standalone CLI.
- Ported feed matching rules, added media classification and isolated optional playback and service clients.
- Added local transfer fixtures, crash recovery checks, formal models, feature matrices and paired benchmark harnesses.
- Added optional seeding limits, including a queue discriminator to keep older workers from ignoring them.
- Corrected storage error reporting and peer exchange behavior. Added proxy, TLS, full-volume, interface, tracker, DHT, web seed and extension negotiation fixtures.
- Separated Android routing from the default build. Added Android CLI linking, an emulator lab, ARM64 Windows and iOS cross-builds and a three-way torrent comparison.

The queue format is new. It does not import a Maglev Android installation.
