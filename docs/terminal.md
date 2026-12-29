# MGL in the terminal

Run `mgl tui` or `mgl ui` in a UTF-8 terminal on Linux or macOS. The CLI
includes the terminal client. It needs `python3` 3.10 or later with the
standard library `curses` module. No packages to install with pip. Use an
80 × 24 terminal or larger for the full table. Compact layouts start at
46 × 16. Other MGL commands work independently of Python.

```sh
cargo build --locked --release -p mgl-cli
export MGL_STATE_DIR="$HOME/.mgl"
./target/release/mgl tui --downloads "$HOME/Downloads/MGL"
```

## Find and save

Type a title and press Enter, or press Enter on an empty prompt for local
suggestions. Selecting a suggestion starts a real search. Paste an HTTP(S)
file URL, magnet or 40-digit v1 hash into the same field to review a download.
To import a local torrent, type its path or drag it onto a terminal that
pastes file paths. Keep the metadata file in place and unchanged until the
worker reads it. A URL ending in `.torrent` saves the metadata file over HTTP.

The controls draw on [Torlink](https://github.com/baairon/torlink).
Press Esc to leave a text field before using letter shortcuts. In a text
field, Ctrl+U clears the line and arrow keys move the cursor.

| Keys | Action |
| --- | --- |
| Enter on a result | Edit the suggested name. Press Enter again to confirm. |
| Space, then D | Mark results, then review the batch. Confirm with Enter. |
| ↑ ↓ or J K | Select a row. Use Page Up and Page Down to jump. |
| S, C, [ and ] | Sort, filter by category or change results page. A new search clears marks. |
| / or A | Return to search or enter a source directly. |
| Tab or Shift+Tab | Cycle through Search, Transfers and Indexers. From the initial prompt Shift+Tab goes straight to Indexers. |
| I | Open Indexers. Space toggles a source, D restores the six defaults and Enter returns to search. |
| T | Open Transfers. Active jobs stay at the top. |
| P, R, X | Pause, resume or retry, or cancel. Cancellation needs Y to confirm. |
| V or D in Transfers | Verify a finished download or remove an inactive job. Removing a job discards partial work and preserves published files. |
| W in Transfers | Start a worker for an existing queue. |
| Ctrl+P during torrent name entry | Toggle private discovery for a directly supplied torrent. Check this before confirming. |
| ? or F1 | Open the key guide. |
| Esc, then Q | Exit from a text field. Ctrl+C also quits. |

## Where the downloads go

New outputs use a single file or folder name inside `~/Downloads/MGL` by
default. Change this with `--downloads`. Each torrent gets a dedicated
directory. Duplicate names in a batch get numbered suffixes. The review
screen lists each name. Esc during a batch stops after the current item.
Only items that remain unqueued stay marked for retry.

The queue is shared with the CLI. Use the same `--state-dir` or
`MGL_STATE_DIR` for both. Otherwise the default is `.mgl` in the working
directory. Opening the TUI alone leaves the worker idle. Adding or resuming a
job starts a worker for **all ready transfers**. W can start it manually.
Quit normally to let this worker checkpoint active jobs. A force-killed
terminal client may leave its worker running. Speed and time remaining are
estimates from recent progress samples.

For transfers that should keep running after closing the TUI, run
`mgl run --watch` separately and use `mgl tui --external-worker`.
Verification requires an idle queue and exclusive worker ownership. Stop an
external worker before verifying. The TUI follows MGL's existing seeding
defaults. It does not start ongoing seeding on completion.

## Search and privacy

The Indexers tab starts with MGL's six defaults and lists non-adult built-ins
and configured [Torznab connectors](search.md#jackett-and-prowlarr).
Changes apply to this session only. Review the selection before entering a
sensitive query. A search waits for the combined response and reports
per-source failures. Downloads continue while the search runs. MGL checks
each selected result against the same query, sources and privacy policy
before queueing it. Changing indexers discards stale results.

Use a trusted host. The UI calls the local CLI without a shell. URLs, magnets
and search terms may be briefly visible in process arguments. Full requests
are stored in plaintext in the private queue. Never share that directory,
screenshots of sensitive activity or terminal logs. See [SECURITY.md](../SECURITY.md).

## Development

The [terminal client](../ui) is embedded in the Unix desktop CLI. The
launcher stages its three source files in a private temporary directory,
replaces itself with isolated Python and removes those files before entering
the terminal. To iterate without rebuilding, run `python3 ui --bin target/debug/mgl`.
The UI only uses CLI JSON. The engine owns the queue, search and transfers.

```sh
cargo build --locked -p mgl-cli
MGL_BIN=target/debug/mgl python3 -m unittest discover -s ui -v
```

The tests cover keyboard navigation, redaction, selection, worker shutdown,
resume, verification and terminal restoration. Sources are local fixtures.
Torrent tests in this suite use queued jobs with no live peer discovery.
