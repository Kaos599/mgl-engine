# Paired HTTP benchmark

Run on a quiet Unix system with Python 3.11+, Rust, Git, tar and a checkout containing the Maglev v1.8 commit.

```sh
python3 benchmarks/http/pair.py ../Maglev --pairs 10 --mib 64 --segments 4
```

The script archives the pinned source into a temporary directory, making one constructor public in that copy. It compiles the original Maglev core as an rlib with JNI off, then links both drivers into one executable using the same Cargo graph and TLS verifier. The benchmark passes no torrent session to Maglev and an unlimited HTTP session to the extracted driver. Each trial starts a new process and an empty work directory. The harness excludes one warmup per driver and alternates the measured order. Every file is checked against an independently generated SHA-256.

The Python loopback server serves a fixed repeated 1 MiB block, honoring ranges with a strong ETag. Throughput covers add through shutdown, including polling every 2 ms and writing metadata. The one-file adapter, queue database, process startup and external verification pass fall outside the timed window. Resource counters cover the whole child process. CPU is user plus system time. Peak RSS and block counters follow the host's wait4 units. On Linux these are KiB and 512-byte blocks respectively. Process-to-body response time runs from launching the child to completion of response headers for the first body larger than one byte. It includes process startup and the one-byte probe and does not measure precise end-client time to first byte.

For a quick functional comparison use `--profile dev`. Use a release build for performance decisions. Set `CARGO_TARGET_DIR` to a dedicated directory to keep the paired executable for repetition via `--binary` with the same profile. Do not compare different profiles or silently discard a change over 5%. Check raw runs, CPU scheduling and storage variance before attributing a change to the code.

## Optimized comparison

The [release run at 2e22cba](results/release-2e22cba.json) used two logical CPUs on Linux x86-64, 128 MiB files, four segments and 12 alternating pairs. Every transfer passed the independent digest check. Median throughput differed by +0.066%. This is evidence of parity on this local fixture. It does not establish an improvement or predict performance on mobile networks, HTTPS origins or other filesystems.

| Median | Maglev v1.8 | MGL |
| --- | ---: | ---: |
| MiB/s | 235.05 | 235.21 |
| Process CPU seconds | 0.13963 | 0.13880 |
| Peak RSS in KiB | 34,252 | 34,252 |
| Blocks written | 262,224 | 262,224 |
| Process to body response in ms | 6.873 | 6.678 |

## Development measurements

The [raw runs](results/) use the same debug executable on x86-64 Linux with four logical CPU equivalents of aggregate quota and five available logical CPUs. The baseline is Maglev v1.8 at the commit recorded in each JSON file. The MGL side uses the measured protocol path from `0e0a3330cf998b69ad0b92a0dba11f6d6c0106ac` with the paired harness from `c56ae67`. Later staging and test-only fixes are outside the measured path. The one-segment control disables splitting. Affinity applies to both the driver and Python origin, for example `taskset -c 4 python3 benchmarks/http/pair.py ../Maglev --profile dev --segments 4 --pairs 16`. The first trial series predates process accounting. More recent JSON includes the elapsed time and changes to cgroup counters during the whole series, including concurrent tasks and warmup.

| Series | MiB per file | Segments | Pairs | Maglev MiB/s | MGL MiB/s | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Initial](results/dev-initial.json) | 64 | 4 | 6 | 108.03 | 62.29 | −42.34% |
| [Shared machine](results/dev-shared.json) | 64 | 4 | 12 | 46.24 | 32.04 | −30.72% |
| [Two CPUs, single stream](results/dev-two-cpu-single-stream.json) | 64 | 1 | 12 | 68.52 | 63.68 | −7.07% |
| [Two CPUs, four streams](results/dev-two-cpu-four-streams.json) | 128 | 4 | 12 | 66.75 | 83.78 | +25.52% |
| [One CPU](results/dev-one-cpu.json) | 64 | 4 | 16 | 75.26 | 43.22 | −42.58% |
| [Quiet, unrestricted](results/dev-quiet.json) | 64 | 4 | 16 | 214.64 | 197.57 | −7.95% |
| [Quiet, one CPU](results/dev-quiet-one-cpu.json) | 64 | 4 | 16 | 249.87 | 255.26 | +2.16% |

### Investigation under concurrent builds

The first five rows ran alongside other builds or tests. Both sustained regressions and improvements require investigation. The initial six pairs split three wins each. Individual samples ranged from 31.4 to 253.7 MiB/s and the means were 109.88 and 110.56 MiB/s. The medians differed sharply. On the 12-pair shared-machine repeat, median write counts were 131172 and 131168 blocks, and peak RSS was 31394 and 31294 KiB. Median process CPU time rose from 0.932 to 1.208 s. Median process-to-body response time also rose from 241 to 351 ms before the transfer of the large body.

The single-stream control separated request and disk work from range scheduling. Median CPU time there was 0.471 and 0.472 s, with throughput spanning 12.8 to 188.2 MiB/s. Doubling the payload for four streams reversed the apparent throughput change. That run was CPU-throttled during 869 of 877 periods. Pinning to a single CPU still saw throttling in 629 of 640 periods. The [same-binary control](results/dev-one-cpu-control.json) using `--control` ran Maglev for both groups under that affinity. Its medians differed by 7.65% (64.10 and 69.00 MiB/s). These runs show that scheduling noise alone can exceed the threshold. They cannot exclude a regression or establish release performance parity.

### Quiet repeat

Local builds and the other benchmarks paused during the final two rows. The unrestricted run still showed a median loss above 5%. Its means were 202.70 and 197.82 MiB/s (−2.41%). Six of 16 pairs favored MGL. Samples ranged from 36 to 382 MiB/s. Both drivers wrote a median of 131152 blocks, while CPU time rose from 0.555 to 0.591 s and RSS rose from 29552 to 30160 KiB. The cgroup experienced throttling in 5 of 266 periods.

The quiet single-CPU repeat eliminated quota throttling. It measured 0.200 and 0.209 s CPU time, 32548 and 33724 KiB peak RSS, 40.22 and 40.86 ms process-to-body response, and the same 131152 blocks written. The [quiet single-CPU control](results/dev-quiet-control.json) ran Maglev on both sides. Its medians were 243.98 and 270.37 MiB/s (+10.81%), also without throttling. The sign of the MGL throughput difference therefore depends on affinity, with appreciable variation even across identical drivers. The optimized CI run above did not reproduce this loss. The machines and payload sizes also differ, so these results do not isolate a single cause. If the loss recurs in a controlled release build, profile the HTTP-only rate gate and runtime-aware disk operations, two changes on the data path.

### Client time to first byte

Run `python3 benchmarks/http/first_byte.py /path/to/pair` on Linux with strace. This times the first probe request from system call entry to completion of the first read containing HTTP 206. It excludes DNS, connect and process startup. Each transfer uses one segment and verifies the full 1 MiB response. After one warmup per driver, the [12 alternating pairs](results/dev-probe.json) measured medians of 3.468 ms for Maglev and 3.227 ms for MGL. The same development binary and host were used under concurrent builds. Tracing adds overhead and individual observations varied from 1.015 to 33.409 ms. These results are distinct from server-side timestamps and do not establish an improvement.

The [repeat at 7483394](results/release-7483394.json) on a two-CPU AMD EPYC 9V74 runner measured 126.80 and 126.20 MiB/s (−0.47%) with the same optimized workload. Process CPU medians were 0.1163 and 0.1171 s, RSS 34,268 KiB for both, and writes 262,224 blocks for both. Process start to server response measured 6.01 and 6.20 ms. Absolute speeds varied markedly across runners. Compare the paired results within each run.
