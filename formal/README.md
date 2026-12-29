# Transfer models

The 78 imported TLA+ modules and 219 configurations originate in [Kaos599/Maglev v1.8 specs](https://github.com/Kaos599/Maglev/tree/v1.8/specs) under the repository's GPL terms. The runner adapts Maglev's `scripts/check-models.js` for this workspace, with local source mappings and a checksum-verified TLC 1.7.4 download. Some slow configurations have larger wall-clock budgets. State bounds, invariants and expected failures are preserved.

Use Node 20 or newer, a JDK (21 recommended) and curl. The first run downloads the jar into `target/tla`. Offline, place the matching jar at `target/tla/tla2tools.jar` first. The runner rejects a mismatched SHA-256.

```sh
node scripts/formal.js --jobs 2
node scripts/formal.js formal/resume-body --jobs 2
node scripts/formal.js formal/torrents/Torrents.cfg
node scripts/formal.js --skip-unchanged --jobs 2
node scripts/formal.js --mapped-code origin/dev
```

Together with the MGL worker model there are 223 configurations in 17 families, including 92 intended to hold and 131 counterexamples. An expected failure passes only if TLC violates the specified rule and, where recorded, reproduces its trace length. Timeouts, unexpected rules and missing mapped files fail the run. `--must-pass` runs only the 92 positive configurations. Run both designs and counterexamples in CI. Never accept precomputed pass markers from an untrusted checkout.

| Families | Review focus |
| --- | --- |
| worker | Exclusive ownership, crash recovery, stop acknowledgements and cancellation races |
| add-to-queue, admission, transfer-rules | User-held jobs, release decisions and available space |
| network-governance, startup-restore | Ordering of holds, retries and startup recovery |
| link-downloads, resume-body, sidecar-flush | Response identity, retries, checkpoint ordering and shutdown |
| download-duplicates, download-files, download-timing | Ownership, publication, file changes and elapsed time |
| private-discovery, torrent-admission, torrent-removal | Source restrictions, ticket ordering and stale deletion |
| recheck-publication, torrents | Recheck visibility, seeding, health and slot ownership |

The four larger families link-downloads, network-governance, startup-restore and download-duplicates retain the positive configurations. Other imported families include the rejected designs too. The source tree also contains mobile workflows such as provider copies and UI flows. Their models remain upstream until those integrations migrate.

Each `code-paths.txt` names related code to inspect on changes. These files link review responsibilities, not executable equivalence proofs. Some models include source host behavior still outside MGL, including ticketed add, provider observations and automatic background jobs. A successful TLC run checks the model under its configured bounds. It cannot establish implementation parity. Pair a changed transition with a Rust regression using the same preconditions and verify the observable effect.


## MGL worker contract

[Worker.tla](worker/Worker.tla) abstracts one durable row, the OS ownership lock and the number of tasks still writing it. Recover corresponds to the first SQL update in Engine::run under the lock. Claim sets active and running atomically. Pause, Resume and Cancel commit intent before a worker must drain. Settle maps to the guarded update in Engine::finish. A committed publication may race pause. It cannot revive a cancelled job.

The negative cases demonstrate three mistakes. EarlyResume admits two writers when a pause and resume arrive before the first task drains. RecoverAll requeues an explicitly paused transfer after a crash. BlindSettlement loses a cancellation when the old task returns. The model omits timing, errors within a database transaction, deletion, multiple rows and protocol I/O. Pair the checks with the engine recovery and lifecycle integration tests.
