# Maglev terminal download manager

Launch `maglev` in a UTF-8 terminal or run `maglev tui`. The Ratatui frontend and the Rust engine run in the same process. The native executable needs no language runtime, browser or background service. Use 80 × 24 cells or larger for comfortable reading. Below 46 × 16 the display asks you to resize and ignores ordinary input. Ctrl+C still exits and Esc still stops an active batch after the current item. For unattended sessions use the [JSON CLI](agents.md).

![Maglev train, search field and shortcuts](images/maglev.png)

## First departure

```sh
export MGL_STATE_DIR="$HOME/.mgl"
maglev tui --downloads "$HOME/Downloads/Maglev"
```

The default output folder is `~/Downloads/Maglev`. The default state directory is `.mgl` in the working directory. Keep state private, separate from downloads, and use the same state path for every client. See [data handling](../SECURITY.md).

The first field accepts a title, HTTP(S) link, magnet, 40-digit hexadecimal BitTorrent v1 hash or local torrent path. Press Enter with an empty field to browse sample titles. Selecting one searches eligible sources. For a direct transfer, review its name and destination before pressing Enter to queue. Use a single filename for HTTP and a dedicated folder name for torrents. Existing files stay protected. A URL to a torrent file in this field is an HTTP download. Use `maglev add` for supported remote torrent sources.

Press **F2** in Search to review providers before sending a title. Press **Enter** in Indexers to return with the draft intact. Switching tabs preserves an unfinished title. Press **Esc** to discard it and leave a field, **F1** for shortcuts, **Tab** or **Shift+Tab** to change tabs and **Ctrl+C** to exit. **?** opens help in lists and empty fields. In lists use arrows, J/K, Home/End and Page Up/Down. **Q** quits from a list. Text fields support arrows, Home/End, Backspace, Delete, Ctrl+U to clear and single-line paste up to 8192 bytes.

## Search and indexers

- From a list press **I** for Indexers. Space toggles the highlighted source. D restores the six defaults. Enter returns to the editor. Review the query and press Enter to send it. Disabling every source blocks terminal searches. An agent can save the same setting with `maglev preferences --clear-indexers`.
- **/** edits a title. Search terms go to eligible enabled providers. Inspect source warnings, categories and the last counts or errors under Indexers. Follow [the provider guide](search.md) for Jackett, Prowlarr, Torznab environment variables and privacy limits. Restart after changing endpoint variables. The terminal excludes adult-only indexers.
- **C** changes category and **S** changes sorting. Enter applies the choice and repeats a search with current results. Without current results, check the title in the editor and press Enter to submit. **[** and **]** navigate supported pages. Esc during a search cancels it. Changing search parameters clears marks.
- Press **Enter** on one result to review it or **Space** on each desired row and **D** to review a batch. Inspect filenames and source policies before pressing Enter. Esc backs out. During submission Esc stops after the current item. Successfully queued rows are marked with a check. After a partial batch the other selections remain marked for retry.
- Press **A** for a direct transfer. On HTTP file review press **Ctrl+S** for an expected SHA-256. Clear it to remove the check. On manual torrents **Ctrl+P** toggles private discovery. Indexed results retain the indexer's discovery policy. Seeding can share data with peers.

## Transfers

Press **T** to inspect the queue. The train shows progress when a total is known. Speed and time remaining are estimates from consecutive active samples.

| Key | Action |
| --- | --- |
| P / R | Pause or resume the selected job |
| X / D | Cancel or remove after confirming with Y |
| V | Verify a completed transfer with no active jobs. Stop any external watch worker first |
| W | Start the worker for all ready jobs |
| Enter | Pause a queued or running job, resume a paused or failed one, or verify a completed one |

Cancellation is terminal. HTTP cancellation discards private partials. Removing a stopped record leaves published files intact. Wait for active work to stop before removal or verification.

Adding or resuming normally starts a worker for the whole queue. Exiting shuts down this session's worker. Use W to recover interrupted work. For downloads that outlive the UI, run `maglev run --watch` in another terminal and launch `maglev tui --external-worker`. That mode only submits work and controls queue state. A worker ownership error can leave a job safely queued. Inspect Transfers before retrying.

## Media inspector

Press **M** in a list, enter an HTTP(S) URL, then optionally **H** to supply a Content-Type. Classification is local. **D** reviews an HTTP file download. HLS and DASH detections identify manifests. The terminal saves the supplied resource, without capturing browser traffic or assembling playlist segments.

## Settings

Use **,** from a list or Shift+Tab from the initial editor. Press Enter to edit or toggle. Changes persist immediately. Use Ctrl+U before replacing a number.

| Scope | Controls | CLI |
| --- | --- | --- |
| Shared engine | Parallel downloads (1–64), download and upload caps in bytes/s (0 unlimited), offline hold | `maglev config` |
| New terminal downloads | HTTP segments (1–32), seed after download, private manual torrents | `maglev preferences` |
| Terminal search | Results per provider (1–100), timeout (1–60 seconds), include zero seeds, indexers | `maglev preferences --indexer archive,gutenberg` |
| Appearance | Train animation | `maglev preferences --motion false` or session-only `maglev tui --no-motion` |

Allow at least 16384 bytes/s per torrent slot when limiting bandwidth. Offline mode holds transfers and blocks new searches. Use OS network controls for strict isolation. `maglev preferences --reset` restores terminal defaults, including the public default sources. It leaves engine settings and jobs intact. Restart a running terminal after changing its preferences from another process. CLI search has separate explicit options.

## Verification

```sh
cargo test --locked -p mgl-cli
cargo build --locked -p mgl-cli
MGL_BIN=target/debug/maglev python3 scripts/terminal_test.py
```

The last command uses Python as a Unix pseudo-terminal test driver. The installed binary itself uses Rust. [Native tests](../crates/mgl-cli/src/tui/tests.rs) exercise keys and rendering, [process tests](../crates/mgl-cli/tests/agent.rs) exercise JSON automation, and the [terminal harness](../scripts/terminal_test.py) checks actual transfers and terminal restoration against loopback fixtures.
