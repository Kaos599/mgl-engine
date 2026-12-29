# Maglev CLI and TUI validation matrix

Use this inventory alongside the [terminal guide](terminal.md) and [agent guide](agents.md). The tables describe the desktop build. Run `maglev --json describe` for the installed contract. Check `maglev help COMMAND` for usage and restrictions.

## How to verify a change

| Suite | Coverage and source |
| --- | --- |
| Agent | [Separate CLI processes](../crates/mgl-cli/tests/agent.rs) with closed input, JSON output, exit statuses, file comparisons and persisted jobs |
| Search | [Local catalogs and policy](../crates/mgl-cli/tests/search.rs), [search crate](../crates/mgl-search) and [BitTorrent client](../crates/mgl-cli/tests/torrent.rs) |
| UI | [Native key and render tests](../crates/mgl-cli/src/tui/tests.rs), [backend](../crates/mgl-cli/src/tui/backend.rs) and [artwork](../crates/mgl-cli/src/tui/brand.rs) |
| PTY | [Unix pseudo-terminal](../scripts/terminal_test.py) driving the actual executable with an empty PATH and separate CLI clients |
| Recovery | [Worker and database](../scripts/reliability.py), [soak](../scripts/soak.py), [HTTP](../scripts/http_interop.py) and [independent torrent peer](../scripts/independent_peer.py) |
| Install | [npm and Bun verifier](../npm/verify.mjs), matching native package, fresh prefixes, empty runtime PATH |

```sh
cargo test --locked -p mgl-cli -p mgl-sniffer -p mgl-search
cargo build --locked -p mgl-cli
MGL_BIN=target/debug/maglev python3 scripts/terminal_test.py
python3 scripts/reliability.py target/debug/maglev --rounds 3
python3 scripts/http_interop.py target/debug/maglev
python3 scripts/soak.py target/debug/maglev --cycles 4
```

See the [peer lab](../scripts/consumer_lab/README.md) and [native package procedure](../npm/PACKAGING.md) for additional prerequisites. For candidate verification, use the actual release binary in place of the debug binary. A suite name indicates where to check the workflow. The PTY suite compares every command, option, positional argument and visible alias in this table against the installed CLI. Flags are inventoried individually, while tests use representative valid and invalid combinations.

## Command inventory

Global flags are `--state-dir` and `--json`. Help uses `help`, `-h` or `--help`. Version uses `-V` or `--version`. Both print text. An interactive invocation without arguments opens the TUI. Unattended clients should always supply a command. Exit codes are 0 accepted, 1 failure, 2 usage, 3 missing, 4 conflict and 130 interrupted. After a pipe closes early, reconcile state before retrying.

| Command | Arguments, options and aliases | Expected result and evidence |
| --- | --- | --- |
| `tui` | `ui`, --downloads --external-worker --no-motion | PTY startup, confirmed mutations and terminal restoration. Agent rejects JSON TUI requests with 2. |
| `describe` | — | Agent and Install check schema 1, commands, visible aliases, argument metadata and exit codes. |
| `preferences` | --indexer --clear-indexers --segments --seed --private --limit --timeout --include-dead --motion --reset | Agent, UI and PTY check persistence, reset, rejected conflicts and empty selections. |
| `sniff` | URL, --mime | Agent and PTY classify locally, including HLS and DASH. No origin requests. |
| `indexers` | --adult | Search provider inventory, default IDs, categories and opt-in listing. Configured Torznab servers are separate. |
| `search` | QUERY, --indexer --category --sort --limit --page --after --timeout --min-size --max-size --include-dead --trusted-only --adult --adult-in-all --select --output (-o) --enqueue --no-dht --no-trackers --no-web-seeds --peer --listen | Search and Agent check local results, source errors, exact selection, changed tokens, privacy, downloaded bytes and verification. |
| `download` | URL, --output (-o) --segments --sha256 --header (-H) --proxy --enqueue --priority --not-before --limit | Agent, Recovery and PTY check headers, ranges, restart, digest and signed URL redaction. |
| `add` | SOURCE, --output (-o) --files --first --sequential --seed --seed-ratio-limit --seed-time-limit-mins --private --no-dht --no-trackers --no-web-seeds --peer --listen --upload-limit --enqueue --priority --not-before --limit | Search, Recovery and UI cover magnets, local metainfo, hashes, privacy and bounded seeding. |
| `run` | --watch | Agent drains ready jobs. Recovery checks interruption, resumption and control from another process. |
| `list` | `transfers` | Agent checks fresh and populated queues. |
| `status` | ID | Agent checks stable identity, state and missing records. |
| `pause` | ID | Agent and PTY wait for the writer to stop. |
| `resume` | ID, --enqueue | Agent and PTY verify queued intent and actual completion. |
| `cancel` | ID | PTY and Recovery check terminal cancellation. |
| `remove` | ID | Agent and PTY verify record removal and preservation of completed files. |
| `verify` | ID | Agent and Recovery check final HTTP bytes and torrent pieces. |
| `stats` | — | Agent checks totals before and after removal. |
| `config` | `settings`, --parallelism --download-bps --upload-bps --offline | Agent and PTY verify partial updates and exact byte rates. |

## Terminal screen and keyboard inventory

List shortcuts accept lowercase and uppercase. In a field, printable keys enter text. UI renders exercise 46 × 16, 80 × 24 and 110 × 32. PTY runs start at 112 × 34, exercise the minimum size and resize below it. A passing check does not establish compatibility with every font or terminal emulator.

| Screen or mode | Controls | Expected result and evidence |
| --- | --- | --- |
| First launch and Search field | Type or paste, Enter, F2 for Indexers, Tab, Shift+Tab, Esc | UI and PTY check the train, initial cursor, transfers, settings, suggestions, direct transfer recognition and field dismissal. |
| Global navigation | Tab / Shift+Tab in lists, search or URL input. Left / Right in lists. /, A, T, I, M, comma | UI and PTY exercise Search, Add, Transfers, Indexers, Media and Settings. |
| Lists and menus | Up / Down or K / J, Page Up / Down, Home / End, Enter | UI and PTY exercise selection, eight-row jumps, bounds and activation. |
| Text editing | Left / Right, Home / End, Backspace, Delete, Ctrl+U, bracketed paste | UI checks Unicode-safe edits and rejection of control characters, multiple lines and inputs over 8192 bytes. Pasting into a list opens Search. |
| Keyboard guide | F1 or ?, Up / Down, Esc, Enter, q, F1 or ? to return | UI and PTY check scrolling and return to the previous mode. In nonempty fields use F1. |
| Suggestions | Enter on empty query, navigate, Enter or Esc | UI and PTY check the menu, cancellation and return. Choosing a sample searches selected sources. |
| Results and source status | / to edit, Esc to cancel, [ and ] to page, Enter to review or edit an empty result | Search, PTY and UI check progress, empty results, failed sources, stale responses and pagination. |
| Sort and category menus | S or C, navigate, Enter or Esc | PTY changes sort and category. UI checks that a provider change requires fresh confirmation of a previous title. |
| Indexers | Space toggles, D restores defaults, Enter opens editor | UI and PTY check narrow warning visibility after a toggle, saved IDs, empty selection, no automatic resubmission and Torznab routing. |
| Result and batch review | Space marks, D reviews selected rows, Enter submits, Esc backs out or stops after the current item | UI and PTY check one and multiple selections, duplicate names, partial failure, retained marks and retry. |
| Direct source | A, type or paste, Enter | UI and PTY check HTTP(S), quoted local torrent paths, v1 hashes, malformed magnets and rejection of accidental path searches. |
| File or folder review | Edit name, Ctrl+P on a manual torrent, Ctrl+S on HTTP, Enter, Esc | UI and PTY check destination conflicts, private discovery, digest settings and confirmation. |
| SHA-256 field | Enter saves a valid digest or clears it when empty, Esc returns | UI and PTY check invalid input, correction, preservation of the filename and verified bytes. |
| Transfers | P / R / V, W, Enter for state-specific pause, resume or verification | UI, PTY and Recovery check progress, external ownership, worker startup, graceful exit and restart. |
| Confirmation | X cancels, D removes, Y confirms, Esc or another response declines | UI and PTY verify explicit confirmation and retention after decline. |
| Media URL, result and MIME fields | M, Enter to edit URL, H for MIME, D to review download | UI and PTY check local classification, manifests, redaction and return without a download. |
| Settings and number editor | Comma, arrows, Space or Enter, Ctrl+U, number, Enter or Esc | UI and PTY check the settings table below. |
| Resize and exit | Resize below 46 × 16 then enlarge, Q from a list, Ctrl+C including during submission | PTY and UI check the resize notice, blocked hidden edits, terminal restoration, cancellation and recoverable queued work. |

## Saved settings

UI tests reload the state directory. PTY tests read saved values through a separate CLI process. Shared settings apply to the queue. Preferences supply terminal defaults, independent of CLI search and download flags.

| Settings row | CLI field | Check |
| --- | --- | --- |
| Parallel downloads | config --parallelism | 1–64, default 2, change to 3 |
| Download cap · B/s | config --download-bps | Unlimited at 0, preserve 123457 exactly |
| Upload cap · B/s | config --upload-bps | Unlimited at 0, preserve non-rounded values |
| Offline mode | config --offline | Hold work and block new searches |
| HTTP segments | preferences --segments | 1–32, default 4, accept 7 and reject 33 |
| Seed after download | preferences --seed | Off by default, new torrents only |
| Private manual torrents | preferences --private | Off by default, indexed privacy remains mandatory |
| Results per indexer | preferences --limit | 1–100, default 50 |
| Timeout · seconds | preferences --timeout | 1–60, default 8, reject 0 |
| Include zero seeds | preferences --include-dead | Off by default, toggling invalidates current results |
| Train animation | preferences --motion | On by default, persistent toggle and session override |
| Search indexers | preferences --indexer / --clear-indexers | Open source picker, persist explicit choices, clear, reset to defaults |

## Platform boundary

[CI](../.github/workflows/portable.yml) runs the Unix PTY harness on Linux x86-64, Linux Arm64 and both Mac architectures. Windows x64 runs native process and headless rendering tests. The separate [desktop package jobs](../.github/workflows/desktop.yml) exercise release builds, both installers and Unix PTYs or Windows ConPTY on x64 and Arm64. The iOS engine has a build check. Android uses the headless binary, with an x86-64 emulator check alongside Arm builds. Only claim npm and Bun installation for a native artifact tested on the matching host. Live provider availability and public torrent swarms are outside the deterministic test suite.
