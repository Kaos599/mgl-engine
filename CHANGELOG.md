# Changelog

## Unreleased

- Extracted Maglev v1.8 HTTP, BitTorrent, media and scheduler components into portable Rust crates.
- Added an asynchronous job API, SQLite queue, structured events, exclusive foreground worker and standalone CLI.
- Ported feed matching rules, added media classification and isolated optional playback and service clients.
- Added local transfer fixtures, crash recovery checks, formal models, feature matrices and paired benchmark harnesses.

The queue format is new. It does not import a Maglev Android installation.
