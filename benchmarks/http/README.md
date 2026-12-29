# Paired HTTP benchmark

Run on a quiet Unix system with Python 3.11+, Rust, Git, tar and a checkout containing the Maglev v1.8 commit.

```sh
python3 benchmarks/http/pair.py ../Maglev --pairs 10 --mib 64 --segments 4
```

The script archives the pinned source into a temporary directory, making one constructor public in that copy. It compiles the original Maglev core as an rlib with JNI off, then links both drivers into one executable using the same Cargo graph and TLS verifier. The benchmark passes no torrent session to Maglev and an unlimited HTTP session to the extracted driver. Each trial starts a new process and an empty work directory. The harness excludes one warmup per driver and alternates the measured order. Every file is checked against an independently generated SHA-256.

The Python loopback server serves a fixed repeated 1 MiB block, honoring ranges with a strong ETag. Throughput covers add through shutdown, including polling every 2 ms and writing metadata. The one-file adapter, queue database, process startup and external verification pass fall outside the timed window. Resource counters cover the whole child process. CPU is user plus system time. Peak RSS and block counters follow the host's wait4 units. On Linux these are KiB and 512-byte blocks respectively. Process-to-body response time runs from launching the child to completion of response headers for the first body larger than one byte. It includes process startup and the one-byte probe and does not measure precise end-client time to first byte.

For a quick functional comparison use `--profile dev`. Use a release build for performance decisions. Set `CARGO_TARGET_DIR` to a dedicated directory to keep the paired executable for repetition via `--binary` with the same profile. Do not compare different profiles or silently discard a change over 5%. Check raw runs, CPU scheduling and storage variance before attributing a change to the code.
