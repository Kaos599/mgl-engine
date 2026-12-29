# Queue and worker decisions

## Ownership and durable intent

SQLite holds each request, its reservation, scheduling fields, current intent and last sampled counters. SQLite uses full synchronous commits and the local rollback journal. One process owns the worker lock for each state directory. A worker claims eligible jobs with a single update and checks the offline setting in that statement. Feature-specific builds skip unsupported protocols. Every spawned transfer retains its own reference to the lock. Closing the worker future requests cancellation. For orderly shutdown cancel the token and await the worker.

Controls can come from a different process. Pause, resume and cancel commit intent even when a writer is still draining. Wait until the active flag clears before acting on files. A subsequent owner clears stale activity and requeues interrupted running jobs. It leaves paused and cancelled rows alone. A successful publication that races a pause wins, but a committed cancellation remains terminal. Removing an active row is refused. This protocol is captured by [the worker model](../../formal/worker/Worker.tla).

The scheduler dispatches higher priority first, then lower job ID, without preempting running transfers. It evaluates the earliest start against the system Unix clock. A host can apply the separate calendar and connectivity planners before starting a worker. Use `update_config(ConfigPatch)` for concurrent partial updates. The read, validation and write execute in one immediate transaction. `configure` deliberately replaces the entire configuration. A settings change drains current transfers and restarts eligible work with the new budgets. Each configured slot receives an equal share even if others are idle. A torrent requires at least 16384 bytes/s per limited slot. Downloads without a limit use zero. The Maglev seed planner and storage admission helpers need observations supplied by the host.

## Publication and verification

The jobs table stores absolute canonical destinations, rejects overlapping reservations and binds the request to a checksum. Resume is allowed only if the serialized path still agrees with its reservation. Use a trusted parent directory that stays on one filesystem. The HTTP adapter writes to a private staging folder, checks the optional digest and saves a publication receipt before a no-replace rename. A restart can recognize the file by identity if it was published before SQLite recorded success. Queue cleanup discards the per-job checkpoint after durable completion. A new worker retries interrupted cleanup by inspecting remaining HTTP metadata. Explicit removal also retries cleanup. The torrent wrapper stores the metadata with a checksum and rechecks pieces when restarting. A cancelled torrent retains its files, including resume metadata.

SQLite snapshots are progress observations. Only protocol checkpoints establish which bytes are durable. Counters can go down after recovery. Torrent uploads refer to the current protocol session. `stats` sums retained jobs, excluding removed history. A running worker checks progress and cross-process commands at least once per 125 ms timer cycle, subject to scheduler and disk delays. Task completion and local shutdown wake it directly. An idle watch worker polls the queue every 500 ms. Local broadcast subscriptions are bounded at 256 events. After lag or for cross-process observation, reload the current list. Commands issued through another independently opened handle do not broadcast through this handle.

## API evolution

Use versioned Rust crates and additive changes for stable APIs. The current 0.1 development series can change incompatibly before release. Pin a reviewed Git revision. Future breaking changes before 1.0 require a minor version bump. After 1.0 use semantic versioning. Match non-exhaustive errors and events with a fallback. Queue schema version 1 is separate from crate versions. A reader rejects unknown versions. Do not downgrade a state directory without a tested migration or backup.


## Filesystem assumptions

The queue rejects overlapping paths within one state directory. Windows, macOS and iOS also compare uppercase, NFC-normalized path components. This is conservative even on case-sensitive volumes. OS-specific short names, unusual locale aliases, case-insensitive Linux and Android mounts, hard links and path replacement by external writers need deployment-specific containment. Use a local application-controlled filesystem with no aliases and give each torrent its own directory.

The HTTP adapter syncs payloads and receipts, and on Unix also syncs directories around publication. Torrent shutdown rejects new storage operations and drains in-flight operations before unlocking. A blocked filesystem can delay shutdown indefinitely. A successful database commit does not guarantee persistence of every payload byte or directory entry after hardware power loss. In particular, recheck torrent data and verify published files after an unclean host shutdown.
