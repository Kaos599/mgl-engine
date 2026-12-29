# Maglev terminal UX review

This keyboard walkthrough asks 50 practical questions about the native terminal interface. Ratings describe where someone can find the answer. They are judgments from inspection and local testing, without participant data.

| Findability | Questions | Meaning |
| --- | ---: | --- |
| Visible | 28 | The relevant screen offers a label, action or hint. |
| Guide | 9 | The keyboard guide or another screen reveals the path. |
| Hidden | 3 | A working shortcut or behavior lacks a clear prompt. |
| Outside | 8 | A launch option, environment variable or separate command is required. |
| Missing | 2 | Maglev has no such action. |

## First run and navigation

| # | Practical question | Findability | Answer and path | Evidence |
| --- | --- | --- | --- | --- |
| 1 | How do I open Maglev and start typing? | Visible | Run `maglev` in a terminal. The Search field already has focus. | PTY launch |
| 2 | What can I paste into Search? | Guide | A title, HTTP(S) URL, magnet, 40-digit hexadecimal v1 hash or local `.torrent` path. The hint shows only a subset. | Inspect `landing` and `kind` |
| 3 | Can I explore without sending a search immediately? | Visible | Press Enter on an empty field to browse sample titles. Enter on a sample sends it to eligible selected sources. Esc returns. | PTY single, inspect `step` |
| 4 | Where are the keyboard shortcuts while I type? | Visible | F1 opens Keys even in a populated field. Scroll with ↑ and ↓. F1 or Esc returns to the field. | PTY small, inspect `input` |
| 5 | Why does pressing I insert a letter instead of opening Indexers? | Visible | Letter shortcuts work in lists. While typing, the Esc hint leads back to list shortcuts. F2 opens Indexers directly. | Inspect `HELP`, `overlay` and `input` |
| 6 | Can I check Settings without losing an unfinished title? | Visible | Shift+Tab opens Settings from Search. Tab returns with the draft intact. Esc exits the editor and discards the draft. | PTY narrow, inspect `switch` and `input` |
| 7 | How do I clear or correct a long paste? | Guide | Ctrl+U clears the field. Use Home, End, arrows, Backspace and Delete for edits. Paste one line up to 8192 bytes. | Test source `landing_input_help_and_safe_paste` |
| 8 | How do I jump through a long list? | Guide | Use ↑ and ↓ or K and J. Page Up and Page Down move eight rows. Home and End jump to the extremes. | Inspect `HELP` and `step` |
| 9 | How small can I make the window? | Visible | At 46 × 16 the launch shortcuts still fit. Smaller windows request a resize and block ordinary input. Ctrl+C still works. Widen for more columns and controls. | PTY narrow, paging, resize and small |
| 10 | How do I exit from a field or list? | Visible | Press Ctrl+C in either. Q exits from a list. In an editor, Q types a character. | PTY small and launch, inspect `input` |

## Search and privacy

| # | Practical question | Findability | Answer and path | Evidence |
| --- | --- | --- | --- | --- |
| 11 | How do I check who will receive my title before sending it? | Visible | The landing count omits names. Use F2 to inspect enabled indexers before submitting. Enter returns with your draft. Only eligible enabled sources receive the query. | PTY small, inspect `landing`, `indexers` and `find` |
| 12 | Can I turn off every search provider? | Visible | In Indexers, Space toggles each source. With zero enabled, submitting a title prompts for a source and sends no search. | PTY disabled |
| 13 | How do I restore the original providers? | Visible | Press D in Indexers. This immediately saves the six defaults, including public sources. Enter returns to query editing. | PTY settings and disabled, inspect `step` |
| 14 | Can I add my own Torznab server from Settings? | Outside | Set `MGL_TORZNAB_HOME_URL` and `MGL_TORZNAB_HOME_KEY` privately, restart, then enable `torznab:home` under Indexers. | PTY disabled uses a local endpoint, [provider setup](search.md) |
| 15 | Where can I see which provider failed? | Visible | Open Indexers and check Last Search for counts or errors. Changing enabled sources clears the previous results. | Inspect `indexers`, `receive` and `update` |
| 16 | How do I edit a previous title or stop a running search? | Visible | Press / in the list to edit. Esc during a search in list mode cancels pending work. Requests already sent cannot be recalled. | Inspect `input` and `invalidate` |
| 17 | Can I sort or restrict the category? | Guide | In Search results, S opens sort and C opens category. Pick with arrows and Enter. With results this repeats the search. Narrow footers omit these keys. | PTY single, inspect `results` |
| 18 | Will changing providers and sorting resend my previous query? | Hidden | Changing providers invalidates results. Applying a filter then opens the editor for review. Press Enter there to submit. | Test source `filter_shortcuts_cannot_resend_a_title_after_switching_indexers` |
| 19 | Can I browse another page without losing selections? | Visible | Use ] and [ where supported. Changing pages clears marks. Review marked items with D before leaving. | PTY paging |
| 20 | How do I include zero-seed results or wait longer? | Guide | Open Settings and change Include zero seeds, Timeout in seconds or Results per indexer. Defaults are off, 8 seconds and 50 results per source. | PTY settings, inspect `Prefs::default` |

## Review and download

| # | Practical question | Findability | Answer and path | Evidence |
| --- | --- | --- | --- | --- |
| 21 | How can I add a link without treating it as a search term? | Guide | Press A from a list. Add transfer accepts direct sources and rejects ordinary text. Enter opens destination review. | PTY batch, inspect `accept` |
| 22 | Does a link ending in .torrent start a torrent? | Visible | File review identifies HTTP links ending in .torrent as file-only downloads. Use a local `.torrent` path to add its contents or `maglev add` for a supported remote source. | Inspect `kind` and `direct`, [terminal guide](terminal.md) |
| 23 | Can I check one result before committing? | Visible | Enter on a row opens file or folder review. Inspect the provider, policy and name. Esc backs out. Enter again queues it. | PTY single |
| 24 | How do I queue several results at once? | Visible | Space marks each row. D opens the batch for review. Enter queues the batch. Enter on the results list reviews only the focused row. | PTY batch, inspect `review` |
| 25 | Can I stop a batch or retry only failed items? | Visible | Esc stops after the current item. Successfully added rows get a check. Remaining marked rows can be reviewed again with D. | Test source `batch_marks_cancellation_and_partial_retry` |
| 26 | How do I change the destination folder? | Outside | The review shows the directory. Relaunch with `maglev tui --downloads PATH` to change it. Edit the single file or folder name during review. | PTY batch, inspect `destination` and `overlay` |
| 27 | Can I check an HTTP file against a trusted hash? | Visible | On file review press Ctrl+S, enter 64 hexadecimal SHA-256 digits and press Enter. An empty value clears the check. | PTY HTTP and settings, inspect `accept` |
| 28 | Can I restrict peer discovery on one torrent? | Visible | Ctrl+P toggles private discovery on manual torrent review. Indexed results keep their provider policy. Peers can still observe your IP. | PTY batch, inspect `overlay` and `select` |
| 29 | Can I choose only some files from a torrent? | Outside | The terminal offers a destination folder. Use `maglev add SOURCE --output DIR --files 0,2 --enqueue` for selected file indices. | Inspect `overlay` and [CLI inventory](validation.md) |
| 30 | Can I start a job later or assign priority? | Outside | Use `--not-before` with Unix seconds or `--priority` on `maglev download` or `maglev add`. No scheduling controls appear in review. | Inspect `overlay` and [CLI inventory](validation.md) |

## Transfers and recovery

| # | Practical question | Findability | Answer and path | Evidence |
| --- | --- | --- | --- | --- |
| 31 | Where can I see what is downloading? | Visible | Tab from the landing screen opens Transfers. T from any list goes there directly. Check the worker line and selected job state. | PTY small, inspect `step` |
| 32 | Why is the time remaining missing? | Hidden | Speed needs consecutive samples with increasing bytes. An estimate also needs a known total. Select the running job and wait for progress. | Inspect `refresh` and `transfers` |
| 33 | How do I pause a job without losing the option to resume? | Visible | Select it in Transfers. P pauses and R resumes. Enter toggles these actions for queued or running and paused jobs. | PTY HTTP and single |
| 34 | Can I undo cancellation? | Missing | X shows the ID, name and warning. Esc declines. Y confirms permanently. Use P to pause instead. A cancelled transfer needs a new job. | PTY single, inspect `overlay` |
| 35 | Can I remove a stopped record and keep the saved file? | Guide | D in Transfers then Y removes the record. The confirmation says saved files stay. Narrow windows adapt the controls to the state of the job. | PTY batch, inspect `transfers` and `overlay` |
| 36 | How can I check the completed file again? | Visible | Select the completed transfer and press V. Wait for pending work to finish and ensure another worker does not hold the queue. | PTY HTTP, inspect `Backend::action` |
| 37 | What do I do if a job is queued but nothing starts? | Guide | Check Offline and Worker status. W starts all ready work in local mode. In external mode start the separate worker. Check the queue before adding a duplicate. | PTY small and single, test source `busy_owner_retains_committed_job_and_shutdown_releases_lock` |
| 38 | What happens if I close Maglev during a transfer? | Hidden | Ctrl+C stops the local worker. Reopen the same state directory and start ready work with W. The loopback check resumed a queued HTTP job through `maglev run`. | PTY small |
| 39 | Can downloads continue after I exit the interface? | Outside | Run `maglev run --watch` separately and use `maglev tui --external-worker` with the same state directory. | Inspect `start_locked` and [worker instructions](terminal.md) |
| 40 | Where can I see the complete saved path for an existing job? | Outside | Transfers shows the final name. Read `output` from `maglev --json status ID` using the same state directory. | Inspect `Backend::snapshot` and [agent guide](agents.md) |

## Settings, media and automation

| # | Practical question | Findability | Answer and path | Evidence |
| --- | --- | --- | --- | --- |
| 41 | How do I save a numeric setting? | Visible | In Settings press Enter on the row, Ctrl+U to clear, type the value and press Enter. Changes persist immediately. Space toggles switches. | PTY settings |
| 42 | How do I control simultaneous downloads and HTTP connections? | Visible | Parallel downloads sets 1–64 jobs for the queue. HTTP segments sets 1–32 segments per new HTTP download. | PTY launch, inspect `NOTES` |
| 43 | What units do the bandwidth caps use? | Visible | Download and Upload caps use bytes per second. Zero means unlimited. Allow at least 16 KiB/s per torrent slot when limiting. | PTY settings, inspect `NOTES` |
| 44 | Can I hold transfers and stop new searches? | Visible | Toggle Offline mode in Settings. Paused jobs stay paused. Use operating system controls for strict network isolation. | PTY launch, inspect `online` and `NOTES` |
| 45 | Will new torrents keep sharing after completion? | Visible | Seed after download defaults to off. Turn it on in Settings for new torrents. For time or ratio limits use `maglev add --help`. | PTY settings, inspect `Prefs::default` and [CLI inventory](validation.md) |
| 46 | Can I turn the train animation off? | Visible | Toggle Train animation in Settings. For just one session launch `maglev tui --no-motion`. | PTY settings and small |
| 47 | How do I restore all terminal preferences? | Outside | Run `maglev preferences --reset` and restart the interface. This re-enables default providers. Engine configuration and jobs remain separate. | PTY inventory, inspect `preferences` |
| 48 | Can I identify a media link without opening it? | Guide | M from a list opens Media. Enter an HTTP(S) URL, then optionally H for a MIME type. D carries the classification into file review. | PTY launch and narrow |
| 49 | Can Maglev combine an HLS or DASH playlist into a video? | Missing | D in Media reviews the supplied resource. An HTTP download of a playlist saves the manifest only. | PTY narrow, inspect `classify` and `direct` |
| 50 | Can an agent discover commands without driving the terminal? | Outside | Run `maglev --json describe` for the command schema, aliases, options and exit codes. Use `maglev help COMMAND` for constraints. | PTY inventory, [agent guide](agents.md) |

## Findings

- All supported widths show Settings and Keys. The editor hints at Esc and Ctrl+U while typing. Tab changes preserve an unfinished title.
- F2 opens Indexers without transmitting the title. The defaults action identifies its public sources. The HTTP review distinguishes a remote torrent file from opening a torrent.
- At 40 × 12, Enter could submit a hidden download or change a saved setting behind the resize message. The TUI now ignores ordinary keys and paste until the form is visible. Ctrl+C still exits.
- Indexer risk warnings stay visible after a toggle, even at 46 × 16. Invalid numeric settings show their valid range. In external worker mode W explains how to launch the worker separately.
- Narrow transfer screens now show controls for the selected state. The confirmation identifies the affected file and explains permanence.
- A destination picker, per-file torrent selection and scheduling have no in-session controls. Questions 26, 29 and 30 give the available command paths. Cancellation has no undo, and playlist assembly is unavailable.

## Evidence and reproduction

**PTY** marks a path exercised against the native Linux binary with temporary state and loopback fixtures. No live search service or public swarm was involved. The [terminal harness](../scripts/terminal_test.py) covers the following cases. Each label below identifies one case.

| Label | Test name after `test_` |
| --- | --- |
| launch | `default_launch_settings_and_local_media` |
| inventory | `documented_command_inventory` |
| disabled | `indexers_can_be_cleared_without_falling_back_to_public_search` |
| paging | `search_paging_resize_and_help` |
| resize | `resize_prompt_blocks_hidden_edits_but_allows_exit` and `resize_blocks_hidden_transfer_confirmation` |
| batch | `external_torrent_selection_and_controls` |
| settings | `settings_and_media_across_processes` |
| single | `shortcuts_and_single_result` |
| small | `minimum_window_keyboard_worker_and_recovery` |
| HTTP | `http_pause_resume_verify` |

**PTY narrow** was a separate 46 × 16 walkthrough. Type a draft, press Shift+Tab then Tab, confirm the draft, press Esc then M, enter a loopback URL without an extension, set `application/dash+xml` via H and press D. Check that the DASH label remains, press Esc, wait for Enter URL, then quit with Q. The fixture received no request.

**Inspect** refers to the [key handlers](../crates/mgl-cli/src/tui.rs), [rendered labels](../crates/mgl-cli/src/tui/view.rs), [settings](../crates/mgl-cli/src/tui/prefs.rs), [engine adapter](../crates/mgl-cli/src/tui/backend.rs) or linked command references. **Test source** means the named [Rust case](../crates/mgl-cli/src/tui/tests.rs) or [adapter case](../crates/mgl-cli/src/tui/backend.rs) was read for the review. These labels do not claim a separate execution of those cases.

```sh
cargo build --locked -p mgl-cli
MGL_BIN=target/debug/maglev python3 -B scripts/terminal_test.py
```
