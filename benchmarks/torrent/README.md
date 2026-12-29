# BitTorrent loopback measurements

These are development smoke runs. The shared Linux 6.18.64 x86-64 host had an AMD EPYC 9V74 and a four-CPU cgroup quota. The first two runs overlapped other builds, which were paused for the last run. The compiler was rustc 1.101.0 (4fe83d837) with Cargo's unoptimized dev profile and debug symbols disabled. The initial MGL transfer and protocol sources were at f00bd81e2978a3807c3d802cc241f9c70f5a4a0a. The first two runs used the same binaries. The follow-up rebuilt from the torrent sources at 45edf57f4c631d8aa6b750229d2ee0361e41d42c. The Python wrapper in c56ae67 also records binary fingerprints and process resource use.

From the MGL Engine root, give the [driver](../../crates/mgl-torrent/benchmarks/compare.py) a clean Maglev v1.8 checkout at de80a1dcf3865e2352f253a4783e006f95d6b5ea.

```sh
python3 crates/mgl-torrent/benchmarks/compare.py ../Maglev --profile debug --mib 16 --rounds 3
python3 crates/mgl-torrent/benchmarks/compare.py ../Maglev --profile debug --mib 16 --rounds 5 --reuse-build
# After updating MGL and pausing unrelated builds
python3 crates/mgl-torrent/benchmarks/compare.py ../Maglev --profile debug --mib 16 --rounds 5
```

The [fixture](../../crates/mgl-torrent/benchmarks/transfer.rs) transfers 64 pieces of 256 KiB from one fresh loopback TCP seed to a fresh receiver per process. It disables trackers, web seeds, multicast discovery and DHT. Execution order alternates between the two binaries each round. Both must match the source byte for byte. The original Maglev creator emits a redundant empty hash at this exact piece boundary, which its own protocol accepts. MGL fixes that creator bug.

Timing starts immediately before receiver setup. Initialization includes local storage setup. Throughput divides 16 MiB by wall time through verified completion, including initialization. Return time additionally includes session shutdown, which has a one-second delay. The baseline calls Maglev's tagged protocol fork directly, omitting Android services and app scheduling. MGL goes through the public adapter including directory locking, metadata validation and a durable checksummed resume file. Linux `wait4` CPU, peak RSS and block I/O include payload generation, seeding, transfer, final byte comparison and teardown. Binary sizes describe the two fixture programs.

## Medians

| Run | Implementation | Initialization (ms) | Verified throughput (MiB/s) | Returned (s) | CPU (s) | Peak RSS (KiB) | Input / output blocks |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [3 rounds](smoke.json) | Maglev | 36.435 | 10.95 | 2.470 | — | — | — |
| 3 rounds | MGL | 27.877 | 11.82 | 2.406 | — | — | — |
| [5 rounds](repeat.json) | Maglev | 17.657 | 5.76 | 3.780 | 2.662 | 61,484 | 0 / 65,568 |
| 5 rounds | MGL | 50.918 | 7.10 | 3.498 | 2.838 | 61,524 | 0 / 65,576 |
| [5 quieter rounds](quiet.json) | Maglev | 6.593 | 14.77 | 2.088 | 3.195 | 57,396 | 0 / 65,552 |
| 5 quieter rounds | MGL | 29.019 | 17.94 | 1.896 | 2.374 | 59,304 | 0 / 65,576 |

The repeat showed 33.261 ms more initialization time and 6.6% more process CPU for MGL. Inspection found an HTTPS client built for disabled web seeds, so MGL now skips that work. The lock, additional metadata checks and resume file synchronization remain. Both implementations showed large timing variation. With identical binaries, the baseline median throughput nearly halved between trials. Repeat CPU samples ranged from 2.18 to 4.69 s for Maglev and 2.20 to 3.68 s for MGL. The second run also saw one MGL return 1.63 s after verified completion. The shared host cannot distinguish these effects from scheduling or storage delays. The initial MGL harness binary was 1.6% larger. These results do not establish a speedup or release parity.

The follow-up included the client change and the uTP dependency update to ringbuf 0.5.3. All paired measurements used TCP. With other builds paused the median initialization gap was still **22.426 ms**. The baseline binary was unchanged. Its observed throughput ranged from 10.90 to 32.54 MiB/s. MGL ranged from 12.78 to 25.40 MiB/s. The CPU regression did not recur.

To investigate the initialization cost, [a separate probe](sync_probe.py) timed the two fsync calls involved in saving a small resume file. Run `python3 benchmarks/torrent/sync_probe.py` with the same `TMPDIR` as the transfer benchmark. Across [15 samples](sync.json) on the same overlay filesystem after other builds resumed, those calls alone took a median 86.62 ms combined. Synchronization is a plausible source of latency and is required for crash safety. This separate test under load cannot attribute a specific fraction of the quieter startup gap to disk I/O. Further measurements should time the individual initialization steps inside the receiver and use the driver defaults on an idle machine for the five-round, 64 MiB release comparison.

## Optimized reruns

Separate jobs used AMD EPYC 9V45 Linux x86-64 runners, rustc 1.101.0 and seven alternating pairs of 64 MiB TCP transfers. Both measured verified throughput within 2% of the baseline. These trials exclude the Android service and use the same release profile for both fixture binaries.

| Source | Initialization, µs | Verified MiB/s | CPU, s | Peak RSS, KiB | Written blocks | Fixture bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Maglev first | 584 | 233.07 | 0.6104 | 145,044 | 262,168 | 10,774,336 |
| [2e22cba](release-2e22cba.json) | 1,777 | 230.61 | 0.6145 | 144,500 | 262,184 | 10,979,736 |
| Maglev repeat | 641 | 227.73 | 0.6078 | 144,276 | 262,168 | 10,774,336 |
| [7483394](release-7483394.json) | 1,824 | 227.47 | 0.6103 | 144,784 | 262,184 | 11,009,712 |

The second run includes the storage lease and UTC-only dependency graph. Initialization overhead was 1.193 ms in the first run and 1.183 ms in the second. The repeat confirms a persistent startup cost beyond the 5% threshold. Additional metadata work and durable storage are candidates for targeted profiling. The comparison cannot isolate them. Startup of an existing torrent also needs a full piece recheck and was not measured here. No blanket performance parity claim is warranted.

## Protocol control and offline recheck

The updated harness adds a third executable, `fork`, which uses the extracted low-level protocol directly. It shares the same receiver code with `maglev`. The `mgl` binary uses the public adapter. Each trial rotates the launch order and compares all receiver bytes twice. After the initial transfer and receiver shutdown it stops the seeder, reopens the same directory with a fresh receiver and no peer, and measures elapsed time to initialization and verified completion. Restart includes reading and rechecking the file on a warm filesystem. CPU, memory and I/O now cover both sessions. Avoid comparing these counters with earlier single-session runs. The baseline still omits Android scheduling and application-level persistence.

```sh
python3 crates/mgl-torrent/benchmarks/compare.py ../Maglev --mib 64 --rounds 9
```

The [ae309ee run](release-ae309ee.json) completed nine optimized rounds on Linux x86-64 with rustc 1.101.0 and an AMD EPYC 9V74. The extracted protocol initialized in 539 µs versus 575 µs for the original. The public MGL adapter took 1,722 µs. Its offline recheck reached verified completion in 47.856 ms versus 47.321 ms for Maglev. See the [report](../../REPORT.md) for the full comparison and interpretation.

## Local metadata stages

Run `cargo test --locked --release -p mgl-torrent --lib startup::local_file_stages -- --ignored --nocapture` on an idle host. The [probe](../../crates/mgl-torrent/benchmarks/startup.rs) alternates 12 pairs for each of two generated v1 metadata files. Their piece tables describe 64 MiB and 16 GiB layouts at 256 KiB per piece. The probe writes only metadata. It times directory creation and locking, a bounded local read, parsing and path validation, then writing and publishing the checksummed resume record with the production durability calls. Every saved record is loaded and compared after timing.

The previous path recreates the Tokio read and repeated decode from 05be8e4. Both cases use the same validation, storage and runtime code. Compare medians within each layout. These warm local file measurements exclude session setup, peers, payload creation and the initial piece check. Use the separate three-way transfer fixture for end-to-end results. The probe reports nanoseconds without imposing timing assertions.
