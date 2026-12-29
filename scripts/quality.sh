#!/usr/bin/env bash
set -euo pipefail
# Keep vendor source formatting and upstream patches independently auditable.
for manifest in crates/*/Cargo.toml examples/sdk/Cargo.toml; do
    cargo fmt --manifest-path "$manifest" --check
done
cargo clippy --locked --workspace --all-features --all-targets
cargo tree --locked -p mgl-engine --edges normal --no-default-features --features http --prefix none > target/http-tree
cargo tree --locked -p mgl-engine --edges normal --no-default-features --features torrent --prefix none > target/torrent-tree
if grep -E '^(librqbit|mgl-torrent|roxmltree|aes |cbc )' target/http-tree ||
   grep -E '^(mgl-http|roxmltree|aes |cbc )' target/torrent-tree ||
   grep -E '^(mgl-(media|feeds|debrid|streaming|sniffer)|jni |tauri |expo )' target/{http,torrent}-tree; then
    echo "Unexpected optional dependency" >&2
    exit 1
fi
