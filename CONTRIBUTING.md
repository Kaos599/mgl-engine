# Contributing

Use a feature branch from `dev`. Send focused pull requests to `dev` with a regression test and the commands that verified the change. Leave promotion to `main` for explicit maintainer approval.

Install stable Rust with rustfmt and Clippy, a C/C++ toolchain, CMake and Perl for native dependencies. The integration lab uses Python 3.11 or newer and OpenSSL 3 on Linux. Node and Java run [TLC](formal/README.md). Keep a clean copy of Maglev v1.8 alongside this repository for paired measurements.

```sh
bash scripts/quality.sh
cargo test --locked --workspace --all-features
cargo test --locked -p mgl-engine --no-default-features --features http
cargo test --locked -p mgl-engine --no-default-features --features torrent
cargo build --locked -p mgl-cli
python3 scripts/reliability.py target/debug/maglev
python3 scripts/http_interop.py target/debug/maglev
python3 scripts/consumer.py
node scripts/formal.js --jobs 2
```

For Linux-only cross-client testing, follow the [consumer and peer lab](scripts/consumer_lab/README.md). The peer test uses CPython 3.12 with a pinned Linux x86-64 wheel in a temporary environment. The Rust client checks use a local Git checkout and new Cargo lockfiles.

For lifecycle changes, first state the invariant in a model and record a failing design. Test the corresponding implementation with local fixtures. Keep private credentials and signed URLs out of fixtures and logs. Include a clear account of output ownership and recovery when changing storage code. Report measurements with the compiler, machine, settings, number of trials, and source revisions. Investigate differences over 5% before claiming performance parity.

Update the [migration inventory](MIGRATION.md), [parity matrix](PARITY.md) and [roadmap](ROADMAP.md) with the evidence. Do not reformat the vendored upstream tree as part of unrelated changes. Record every fork delta in the patch inventory. Preserve original notices and review the licences of any new dependencies.
