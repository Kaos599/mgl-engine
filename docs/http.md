# HTTP downloads

The HTTP implementation is extracted from [Maglev v1.8](https://github.com/Kaos599/Maglev/tree/de80a1dcf3865e2352f253a4783e006f95d6b5ea/native/maglev-core/src/http_dl). The package depends on mgl-policy for storage and scheduler rules. Its default build needs neither librqbit, JNI nor the media codecs.

## Download one file

```rust
use mgl_http::{Request, download};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), mgl_http::Error> {
    let stop = CancellationToken::new();
    let request = Request {
        url: std::env::args().nth(1).expect("URL"),
        output: "my-download.bin".into(),
        segments: 4,
        ..Default::default()
    };
    download(request, stop, |p| {
        eprintln!("{} bytes of {:?}", p.downloaded, p.total);
    }).await
}
```

Use Tokio with the time, networking and multithreaded runtime enabled. A single-thread runtime performs synchronous disk operations on the runtime thread. Use a multithreaded runtime for slow volumes. The progress callback should return promptly. A received byte count can decrease after validation forces a restart.

Pass an expected SHA-256 as 64 hexadecimal digits in `sha256` to check the completed content before publication. Set `limit_bps` to a byte rate, or zero for unlimited. For a shared HTTP budget, create one `Arc<Session>`, call `set_download_bps`, and pass a clone to every `download_with_session`. The default `download` creates its own session.

Set request headers, including Cookie or Authorization, using `Request::headers`. The HTTP adapter sends them to the original origin only. Range, framing and proxy authorization headers are reserved. Configure the proxy using `Request::proxy`. Keep serialized requests private. Even URLs may contain credentials. The host must choose trusted output and state directories and set restrictive permissions, including Windows ACLs.

## Stop, resume and publish

1. Call `cancel()` on a clone of the token and await the result. Cancellation stops work, syncs the latest checkpoint when possible, and leaves partial data in place. Publication may already have completed.
2. Call `download` again with a fresh token, the same URL, headers, output and state directory. The session restores its range sidecar and revalidates the remote representation. The transfer can restart from zero when the server cannot resume. A changed validator may fail the transfer. Retry only when prepared to restart.
3. Use `discard(&request)` while stopped to remove the job's partial and checkpoint files. It does not delete the published file. A failed pre-publication checksum discards the bad staging data so a retry can fetch fresh bytes.
4. Queue owners can set `state_dir` to a dedicated private directory. A completion receipt is written before moving the staged payload to the exact destination. It records the file identity, byte count and modification time. A second call after a worker crash can recognize this output and recheck a requested digest. After the queue commits completion, discard the receipt. Without `state_dir`, successful transfers clean up their own metadata.

Before moving the completed file the adapter flushes the staged data and the receipt. On Unix it also flushes the directories that contain the data, staging directory, receipt and receipt directory. After the no-replace move, it flushes the output and staging directories again. An I/O failure at a barrier returns a storage error. If the destination is already visible, retry with the same request. The adapter validates the retained receipt and repeats the directory barriers before reporting completion. This also works for a standalone transfer whose final directory flush failed. Avoid calling `discard` until this recovery step succeeds.

These guarantees depend on the volume and hardware honoring sync calls. A Unix filesystem without directory sync support can refuse publication. Windows flushes the file handles, but directory entries have no equivalent portable barrier here. Recovery after an OS crash or loss of power on Windows is best effort. A normal process restart can still replay a matching receipt. No cross-filesystem transaction spans the download and the host's queue.

Parts and sidecars live on the destination filesystem, inside a private directory next to the destination. Metadata is stored under `state_dir` when configured. On Unix the private directory must be owned by the effective user and inaccessible to other users. Volumes without Unix permission support, including some Android shared storage volumes, may require an app-private staging destination and a separate host delivery step. No Android storage permission is requested.

## Behavior inherited from Maglev

The driver probes with a one-byte range. Splitting requires a file of at least 8 MiB, a usable validator and evidence that the server honors ranges. It caps requests at 32 parallel connections and writes each range at its assigned offset. Invalid or refused segments trigger the original fallback and retry rules. Server load, `Retry-After`, changed validators, truncated bodies, local redirects and storage failures feed the original state machine. The sidecar records flushed positions, with file identity and content evidence used to protect unrelated files.

The lower-level `http_dl::Downloads` manager retains the original list, governance, host cookies, sign-in, link refresh, sorting, duplicate and publication APIs. `Downloads::new` takes a Tokio handle, shared HTTP session, private session directory, default destination directory, optional proxy and governance tags. Only one manager should own a session directory. Call `pump` after restoration, use `set_blocked` when governance changes, and call `shutdown` before dropping the runtime. The manager's JSON options and snapshot wire formats are compatibility interfaces. They can evolve separately from the one-file adapter.

Use the optional `hls` and `dash` features for their respective readers. Call `probe_stream`, choose the advertised variant and audio IDs, then pass the selection in the `stream` field of the manager's add options. Separate tracks, remuxes and audio extraction require a host postprocessor that reports success with `finish_mux`. The one-file adapter does not perform those steps. The share-link resolver recognizes Google Drive, OneDrive and MediaFire URLs. Provider behavior is tested against local fixtures and can change independently of the engine.

## Port notes and limitations

- The Maglev split scheduler, transition rules, request client, redirect walker, ALPN fallback, TLS provider selection, sidecar and recovery algorithms are preserved. The original librqbit session's rate gate is replaced by the portable HTTP pacer. The host owns budgets spanning protocols.
- Maglev's completion receipt book remains separate from its application UI. The Android torrent journal, JNI bridge, provider-account host, converter and UI are excluded. One upstream debrid test depending on that host is excluded from this crate.
- The former torrent SHA-1 wrapper used for rendition and legacy receipt identifiers is replaced with ring using the same digest. Windows uses handle-based identity, positional reads, volume queries and no-replace moves. Directory-relative recovery of legacy Android takeovers is Unix-only. No direct import of an Android profile is supported.
- This workspace patches the TLS verifier. A downstream Android workspace must apply the same patch at its root or initialize reqwest's Android platform verifier itself. The TLS provider fallback for kernels without getrandom is retained.
- The default build excludes the optional HLS AES/CBC and DASH XML dependencies. Unit tests enable the readers via development dependencies to exercise the imported fixture suite. Build each feature separately for dependency isolation.

Run `cargo test -p mgl-http --all-features` for the imported cases and `cargo test -p mgl-http --test standalone` for the public adapter. POSIX file and fault-injection tests in the driver are Unix-only. The [paired benchmark](../benchmarks/http/) exercises both protocol drivers against one loopback origin.

## Local CLI interoperability lab

On Linux with Python 3.11+ and OpenSSL 3, run the following from the repository root.

```sh
cargo build --locked -p mgl-cli
python3 scripts/http_interop.py target/debug/maglev
```

Two loopback listeners serve a deterministic file directly and through a simulated HTTP proxy. The proxy answers from memory and never forwards traffic. The test uses synthetic header values, a temporary queue and a short-lived certificate. It leaves the host trust store unchanged.

The first job is queued in one process and completed in another. The lab checks the range probe, three conditional ranges, SHA-256, proxy authentication and retention of origin headers through a same-origin redirect. A redirect to the literal `127.0.0.1` then exercises Maglev's direct loopback exception. The new origin must receive neither the original headers nor the proxy authorization. The lab also checks redaction in CLI output and rejection of caller-supplied `Proxy-Authorization`.

For HTTPS, the proxy terminates a local CONNECT tunnel with a self-signed certificate for `localhost`. The expected outcome is a certificate alert, a failed job and no output file. This checks rejection of an untrusted issuer and the headers sent to the proxy. Successful public-CA handshakes require separate coverage.

### Trusted HTTPS driver test

The Linux unit suite uses the same Python and OpenSSL prerequisites for a positive HTTPS transfer. Run the specific test with

```sh
cargo test --locked -p mgl-http --all-features --lib tls_transfer_trust_is_local_to_the_client_and_checks_the_hostname
```

The fixture creates a temporary CA and issues a one-day certificate valid only for the loopback IP address. The test registers the CA on a single reqwest client through `tls_certs_merge`. The download manager probes the local HTTPS origin, writes the response to disk and checks the complete file against 4,096 expected bytes. Connecting as `localhost` with that client fails hostname validation. Connecting to the correct address with a fresh default client fails issuer validation. The server checks for both certificate alerts.

The workspace's patched verifier uses bundled Mozilla roots and ignores `SSL_CERT_FILE`. Extra trust is confined to the test client. The ordinary CLI exercises the untrusted tunnel above with its default roots. Neither test installs a system CA or disables verification.
