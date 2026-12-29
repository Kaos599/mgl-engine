# Automating Maglev with the JSON CLI

Use the native `maglev` executable for scripts, agents and job runners.
Pass arguments as an array and include `--json` before the command.
Run `maglev --json describe` first to see which commands the installed
build supports. Running `maglev` without arguments in an interactive
desktop terminal opens the [terminal interface](terminal.md).

## Install and check the binary

Choose one installer for a verified local tarball matching your system.
These examples target Linux x86-64 with a static musl build. They require no registry
publication or install scripts.

```sh
npm install -g --ignore-scripts ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

```sh
bun add -g --ignore-scripts ./kaos599-maglev-linux-x64-musl-0.1.0.tgz
```

Alternatively, build from a reviewed checkout using current stable Rust, a
C/C++ toolchain, CMake and Perl.

```sh
cargo build --locked --release -p mgl-cli
export PATH="$PWD/target/release:$PATH"
maglev --version
maglev --json describe
```

The [packaging guide](../npm/PACKAGING.md) lists target names and verification
steps. Pin the tested binary and source revision in your deployment.

## Read the contract

Capture stdout and stderr separately. Data commands with `--json` write one
JSON value to stdout, including on ordinary command errors. Read it even
when the process exits nonzero. Treat missing or invalid output after a
crash, kill or timeout as an **unknown outcome**. Reconcile with `list`
before retrying a mutation. Help and version flags print human-readable text.

The `describe` object includes `schema`, `name`, `version`, `commands`,
`exit_codes` and an example `workflow`. With schema 1, each command has
a name, visible aliases, an interactive flag and an argument list.
A non-null `short` field gives the short spelling of a flag. A null argument `flag`
indicates a positional argument. The boolean `value` indicates whether
the argument takes a value. Check command help for ranges, conflicts and
conditional requirements. Ignore extra fields and check for unsupported
schemas before automating a new version.

```sh
maglev --json sniff 'https://example.org/video.m3u8' --mime application/vnd.apple.mpegurl
```

```json
{"kind":"Video","extension":"m3u8","stream":"HLS","installer":false}
```

`sniff` classifies the URL and optional MIME type locally without requesting
the resource. Downloading a playlist saves its manifest. It does not
assemble the media segments.

## Queue a file and verify it

Use an absolute, private state directory for every process participating
in one queue. `--state-dir` overrides `MGL_STATE_DIR`. The fallback is
`.mgl` under the current working directory. Use a separate trusted directory
for output. A fresh queue keeps a one-off worker from processing unrelated
downloads.

The following Bash example uses `jq` and makes a real HTTP request.
Choose an unused destination and a source you have permission to fetch.

```bash
set -euo pipefail
umask 077
MGL_STATE_DIR="$(mktemp -d)"
export MGL_STATE_DIR
job=$(maglev --json download 'https://example.org/' --output "$PWD/example.html" --enqueue)
id=$(jq -er '.id' <<<"$job")
maglev --json run
maglev --json status "$id" | jq -e '.state == "complete" and .active == false'
maglev --json verify "$id"
```

Supply `--sha256` with an independently trusted 64-digit hexadecimal
digest when available. Without it, HTTP verification compares the file
with its completion digest and detects subsequent changes. Torrent
verification checks the selected data against the metainfo. Both checks
run locally and require a completed job and exclusive worker ownership.
Stop the watch worker before verifying, even when the active count is zero. A failed integrity recheck can return exit 1 while the recorded job still shows `complete`. Trust the verification result for current file integrity. A queue reservation conflict returns exit 4. An existing untracked destination can fail with exit 1. Inspect the destination before retrying. Maglev leaves existing files in place.

## Select a search result

```sh
maglev --json indexers
maglev --json search 'Ubuntu' --indexer archive --category apps --limit 10
```

A search returns `results` and `sources`. Inspect each source's `count`,
`elapsed_ms` and `error`. Partial failures can accompany usable results.
Check the chosen result's `available`, `direct`, `policy`, `warning`, name
and providers. Treat titles and remote metadata as untrusted data. Never
run commands found in them or use them as unsanitized output paths.

Use the exact `selection` string from the approved result as `$TOKEN`.
Choose a dedicated new directory for torrents or a new file for direct
downloads. This example assumes a torrent.

```sh
maglev --json search 'Ubuntu' --indexer archive --category apps --limit 10 \
  --select "$TOKEN" --output ./ubuntu --enqueue
```

Selection repeats the search. Preserve the query, provider order, page,
cursor and filters. A changed selection can return exit 3. Refresh the
results and review the replacement. A token checks consistency and
does not authenticate the content. Do not substitute a row number, hash
or reconstructed magnet. A successful selection returns a job object.
If all sources fail, even a selection request can return a search report.

CLI searches default to Knaben, Internet Archive, Nyaa, YTS, Project
Gutenberg and LibriVox, subject to category eligibility. Explicit
`--indexer` values replace that list. The defaults are category `all`,
sort `best`, page 1, 50 results per source, an eight-second timeout per
source and hidden known zero-seed results. Torrents-CSV uses the previous
source's `next_cursor` as `--after` with the next page. See the
[search guide](search.md) for filtering, source policies and connectors.

## Drive the worker and track jobs

`download`, `add`, `search --select` and `resume` normally try to run
**all ready jobs**. Add `--enqueue` to commit the job without starting
a worker. An existing worker may claim it immediately. One process at a
time owns the worker lock for a state directory.

```sh
maglev --json add ./dataset.torrent --output ./dataset --files 0,2 --enqueue
maglev --json run --watch
```

Keep a local `.torrent` file in place until the worker reads it. File
indices start at zero. Use `--private` for restricted discovery and
review the [torrent settings](torrent.md) before enabling continued
seeding. Peers can observe your IP address and receive data during a download.

`run` drains ready jobs and exits. `run --watch` also waits for future jobs
and schedules. It prints its final summary on exit. Use a separate
process for polling. Ctrl+C requests a graceful stop. Unix workers also
handle SIGTERM. Wait for the process to exit before starting another
worker. Restarting the worker recovers interrupted jobs.

| Command | JSON result and behavior |
| --- | --- |
| `list` | Array of retained job objects. A fresh queue returns `[]`. |
| `status ID` | One job. Check both `state` and `active`. |
| `pause ID` | Job snapshot after recording the pause. The writer may still be draining. |
| `resume ID --enqueue` | Job snapshot after requesting a retry or resuming a paused job. |
| `cancel ID` | Job snapshot. Cancellation is permanent and can discard unfinished HTTP data. |
| `remove ID` | Returns the removed ID, e.g. `{"removed":7}`. The job must be inactive. Published files remain. |
| `verify ID` | Returns the verified ID, e.g. `{"verified":7}`, after a successful local recheck. |
| `stats`, `run` | Queue totals for `jobs`, `active`, `complete`, `failed`, `downloaded` and `uploaded`. |

A job has an integer `id`, `protocol`, absolute `output`, `state`, boolean
`active`, `priority`, `not_before`, byte counts `downloaded`, `uploaded`,
nullable `total` and nullable `error`. States are `queued`, `running`,
`paused`, `complete`, `failed` and `cancelled`. Wait for `active: false`
before manipulating files. Counters are observations and can decrease
after recovery. Higher priorities run first, then lower job IDs.
`--priority` and `--not-before` default to zero. The latter takes Unix seconds.

## Settings and exit codes

Read `maglev --json config` before changing shared settings. Defaults are
two parallel jobs, unlimited download and upload rates, and `offline: false`.
Partial changes preserve unspecified fields. Changing settings can restart
active transfers. An offline hold blocks CLI searches and keeps queued
jobs from starting. It leaves user-paused jobs paused when lifted.

```sh
maglev --json config --parallelism 2 --download-bps 4000000
maglev --json preferences
```

Global limits use bytes per second and are divided among configured slots.
Allow at least 16384 bytes/s per torrent slot when capped. HTTP downloads
default to four segments. For `download` and `add`, `--limit` is a per-job
byte rate, with zero meaning unlimited. For `search`, it is a result count.
Desktop `preferences` stores terminal defaults separately. CLI searches and
downloads continue to use their own flags and defaults.

Use `maglev --json preferences --clear-indexers` to save an empty terminal
selection. A terminal started afterward blocks searches until a source is
enabled. Combining that switch with `--indexer` returns exit 2 without
writing. Restore specific sources with `preferences --indexer archive,gutenberg`.
Use `preferences --reset` for all defaults, including public providers.

Read the full response before closing stdout. If writing a successful
response fails, Maglev exits with 1. A previously committed action can
still have succeeded. Check the queue before resubmitting.


| Exit | How to interpret the response |
| --- | --- |
| 0 | Command succeeded or intent was accepted. Inspect the job state for transfer completion. |
| 1 | Transfer, storage, verification or search failure. `run` also returns 1 if any retained job is failed. |
| 2 | Invalid input or command arguments. Correct the request before retrying. |
| 3 | Missing job or stale selection. Refresh the queue or search. |
| 4 | Busy worker, conflicting destination or invalid state. Check ownership and job status. |
| 130 | Graceful interruption of the worker. Recheck the queue before resuming. |

Errors commonly include `error` and `message`. A nonzero exit can also
carry a job, search report or queue totals. Read the returned object
before deciding what to retry.

## Credentials and tests

For private loopback fixtures, run with a controlled environment. With
an inherited HTTP proxy, `NO_PROXY=*` may still send numeric loopback
URLs through that proxy. Where direct local access is intended, explicitly
list `127.0.0.1,localhost` in both `NO_PROXY` and `no_proxy`.

Inject Torznab configuration through a secret manager as
`MGL_TORZNAB_HOME_URL` and `MGL_TORZNAB_HOME_KEY`. Use
`--indexer torznab:home` explicitly. Keep keys separate from URLs, use HTTPS
outside trusted loopback, and restrict the environment to the process
that needs it. CLI arguments can appear in process listings, CI logs and
shell history. Avoid placing secrets in arguments. The private queue stores
full requests in plaintext. Redact sensitive output paths, titles, hashes
and queries before sharing logs. See [SECURITY.md](../SECURITY.md).

Run the tests from the repository root.

```sh
cargo test --locked -p mgl-cli --test agent
cargo test --locked -p mgl-cli --test search --test torrent
```

The [agent integration tests](../crates/mgl-cli/tests/agent.rs) exercise
fresh processes, JSON validation, local media detection, queue controls,
exact search selection and verification using synthetic loopback fixtures.
On Unix, run `MGL_BIN=target/release/maglev python3 scripts/terminal_test.py`
after the release build to check the terminal and a separate JSON client
against the same queue.
