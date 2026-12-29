# Measurement and reliability lab

Use Linux x86-64, current stable Rust, Python 3.11 or newer, a local filesystem and a clean checkout of Maglev v1.8 at `../Maglev`. These commands write temporary files, run local peers or controlled HTTP servers and make no public swarm requests. Dependency resolution can use the network. Keep a separate output directory per experiment and archive the JSON alongside the git revisions, `rustc -Vv`, host, affinity and load. Do not compare optimized and development builds.

## Reproduction

```sh
cargo build --locked --release -p mgl-cli
python3 scripts/reliability.py target/release/maglev --rounds 2
python3 scripts/soak.py target/release/maglev --cycles 8
python3 scripts/resource_limits.py target/release/maglev
python3 scripts/soak.py target/release/maglev --seconds 86400
cargo run --locked --release -p mgl-engine --example queue_bench -- 10000
python3 benchmarks/measure.py target/release/maglev --rounds 7
python3 benchmarks/http/pair.py ../Maglev --mib 128 --segments 4 --pairs 12
python3 crates/mgl-torrent/benchmarks/compare.py ../Maglev --mib 64 --rounds 9
```

The [4,097 MiB lab](linux/large-file.md) is a separate test. The resource-limit script uses Linux util-linux prlimit to constrain a child. Its default descriptor count targets the local runtime. Use the Rust write-refusal regression for deterministic coverage on other platforms. The 86,400-second command is the extended test option. See [the verification record](../REPORT.md) for completed durations. The virtual network hold is a user-space policy change. It does not switch physical interfaces. Keep the binary, test directory and state on trusted volumes. The default worker tests intentionally terminate only their own child processes.

The [Linux fault job](../.github/workflows/linux-faults.yml) runs on an ephemeral GitHub-hosted worker. It creates two virtual Ethernet links to a private network namespace and fills an isolated 256 MiB tmpfs after the first bytes arrive. It verifies the error, removes the pressure file and remounts at 768 MiB so the 500 MiB reserve and 200 MiB hysteresis fit. The second job resumes after an explicit hold and a route change. This requires privileged fixture setup. The CLI runs as the regular user.

## What each number measures

- [HTTP](http/README.md) runs both implementations in one paired executable with the same Tokio configuration. The timer includes addition, transfer, completion polling and driver shutdown. Every file is hashed after the timed section. The server timestamp is a response-start proxy. The separate syscall trace measures the first probe response as observed by the client.
- [Torrent](torrent/README.md) starts a fresh seed and receiver per trial. The current three executables compare the original protocol library, the extracted fork and the public adapter. Each reopens its verified payload without a peer. Startup includes local preparation, metadata handling and storage initialization. Verified throughput excludes teardown. CPU, peak resident memory and disk blocks include both peers, fixture generation and byte comparison. MGL adds reservation and recovery work.
- [CLI measurements](measure.py) include process startup and teardown. The origin sends 16 MiB. The client verifies a known digest. On Linux `wait4` gives process CPU and 512-byte block counts. From dc7a126, sample VmHWM from procfs after exec. Also record the raw wait4 peak separately because it can reflect memory held by the launcher before exec. Zero physical reads can mean the data was cached. The idle sample includes startup, three seconds watching an empty queue and shutdown. Use a longer observation for steady-state capacity planning.
- [Queue measurements](../crates/mgl-engine/examples/queue_bench.rs) use synchronous SQLite commits. Each of four passes pauses every row. The middle passes also publish and receive a snapshot. Ordering, idempotent operations and filesystem latency affect the difference. It includes durable writes and queries, so it cannot isolate the cost of copying a single message.
- [Recovery](../scripts/reliability.py) times a replacement worker until the final exit and then validates all bytes. Resume offsets, prior progress, disk load and CLI startup affect this time. [Repeated holds](../scripts/soak.py) runs a watch worker, alternates completion and cancellation, and checks for abandoned stages and retained rows.

## Regression policy

Use the same runner type, profile, transfer size, filesystem and workload. Examine raw observations and repeat changes over 5% with alternating order and a same-implementation control. A suspicious change warrants investigation even when throughput rises. For the CLI pass `--baseline benchmarks/NAME.json` to the measurement command to fail on growth above 5% in binary size, elapsed time, response-start delay, memory, CPU or written bytes. This comparison requires a reference recorded on matching hardware. The candidate workflow accepts the same input and stores the binary, checksum and results as CI artifacts. It does not publish packages or releases.

## Development observations

The [local queue run](linux/dev-queue.json) used 1,000 jobs on a shared overlay volume with other builds active. Enqueue took 30.179 s, listing 3.598 ms and reopen with stats 13.593 ms. Pause totals ranged from 13.382 to 27.728 s across the four passes. The two subscribed passes averaged 20.555 s versus 17.202 s without a receiver. Both groups varied substantially, including one subscribed pass faster than either unsubscribed pass. The [CLI sample](linux/dev-resources.json) recorded a 61,351,744-byte development binary, 8.86 MiB/s median throughput and 48,128 KiB median peak RSS. [Two forced exits](linux/dev-kills.json) preceded a 2.343 s recovery. [Eight network policy cycles](linux/dev-holds.json) completed in 53.014 s.

These early integration observations used the in-progress transfer branch, debug symbols disabled, Linux 6.18.64 and rustc 1.101.0. Compilation overlapped source changes and measurement. They are diagnostic data with no single pinned build identity. Use the pinned CI runs in the report for comparisons.


## CLI latency investigation

```sh
python3 benchmarks/measure.py target/release/maglev --compare /path/to/previous/maglev --rounds 12
```

Use the same profile for both binaries. The comparison alternates the order for every pair and rejects a size increase over 5%. Compare the raw process CPU, elapsed time, request and disk counters before making performance claims.

The Linux x86-64 development comparison used 7483394 and dc7a126. The [first six pairs](linux/completion-debug.json) measured 972.7 and 941.3 ms elapsed and 0.859 and 0.981 s CPU. The CPU increase exceeded 5%. A [12-pair repeat](linux/completion-repeat.json) measured 832.2 and 741.8 ms elapsed with 0.797 and 0.792 s CPU. The apparent CPU regression did not repeat. Header-start medians in the repeat were 49.53 and 52.17 ms. The worker change affects completion, and the earlier header medians varied from 76.72 to 161.02 ms. A [recovery rerun](linux/completion-recovery.json) verified the same payload after three process deaths. The [controlled CI comparison](linux/dc7a126-latency.json) uses release binaries. Its elapsed time fell from a median of 285.95 ms to 173.73 ms. See [the report](../REPORT.md) for results, conditions and limitations.

## Combined executable check

[Local release observations](linux/5aac934-release.json) use tree 5aac93428c2f4bb97db777387aaa9e9c1c30a500, the Rust sources used at 05be8e4. The build used three Cargo jobs. Repeat the seven-trial measurement twice with the identical release binary. The additional idle probe starts `maglev --json --state-dir <empty-private-directory> run --watch` and records fields 14 and 15 from /proc/PID/stat at 1, 3, 10, 30 and 60 seconds before sending SIGTERM. Convert ticks using `getconf CLK_TCK`. The [debug measurements](linux/5aac934-combined.json) and [extended policy run](linux/abf13be-soak.json) are separate reliability checks.

## Independent consumers

The [Linux qualification data](linux/05be8e4-consumers.json) records three client checks and three cross-client repair trials. Run the commands in the [lab guide](https://github.com/Kaos599/mgl-engine/blob/14b8eeb36de491ca5d8f070e98e7b27fe84e7624/scripts/consumer_lab/README.md). These are functional checks. The transfer limit and forced termination make them unsuitable for timing comparisons.

## Optimized startup comparison

The [qualification run](https://github.com/Kaos599/mgl-engine/actions/runs/52539297109) at 6f2e9db includes [HTTP pairs](http/results/release-6f2e9db.json), [torrent rounds](torrent/release-6f2e9db.json), [metadata stages](torrent/stages-6f2e9db.json), [CLI resources](linux/6f2e9db-resources.json), [recovery](linux/6f2e9db-recovery.json) and [queue operations](linux/6f2e9db-queue.json). For the HTTP order analysis use zero-based even samples as the first position for MGL and odd samples as the first position for Maglev. The driver discards the initial warm-up pair. For aggregate rate divide 1,536 MiB by the sum of the 12 timed seconds per implementation. For storage, group by piece count and the previous-path flag, then report the median of each field. Calculate the save fraction separately for each observation before taking its median.

The [4ee2b44 verification record](linux/4ee2b44-verification.json) contains commands and observations for two runs of the Linux recovery labs and six alternating pairs of forced-exit trials. The comparison used the binaries identified by SHA-256 in the 05be8e4 consumer record and the 4ee2b44 verification record. Run the pinned [independent peer fixture](../scripts/consumer_lab/README.md) using a CPython 3.12 environment on Linux x86-64.
