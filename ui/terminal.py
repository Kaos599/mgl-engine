"""Interactive terminal for MGL search and transfers."""
from __future__ import annotations

import curses
import os
import queue
import re
import threading
import time
import unicodedata
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

from engine import resembles_link, torrent_path

TABS = ("Search", "Transfers", "Indexers")
SUGGESTIONS = ("Ubuntu Desktop", "Debian Linux", "Fedora Workstation", "Big Buck Bunny",
               "Sintel", "Alice in Wonderland", "The Adventures of Sherlock Holmes")
SORTS = ("best", "seeders", "newest", "size", "name")
CATEGORIES = ("all", "movies", "tv", "anime", "music", "apps", "games", "books", "other")
ENTER = ("\n", "\r", curses.KEY_ENTER)
ESC = "\x1b"
HELP = (
    ("/   A", "Search or paste a URL, magnet or info hash"),
    ("Tab   T   I", "Switch views, open transfers or indexers"),
    ("↑ ↓   j k", "Move selection   ·   PgUp / PgDn jump"),
    ("S   C   [ ]", "Sort, choose category, change pages"),
    ("Space   D", "Mark results and review downloads"),
    ("Indexers", "Space toggles, D restores defaults"),
    ("Enter", "Choose a result, edit its name, then confirm"),
    ("P   R", "Pause, resume or retry a transfer"),
    ("X   D", "Cancel or remove a job after confirmation"),
    ("V   W", "Verify a finished job or start the worker"),
    ("Ctrl+U", "Clear text   ·   Ctrl+P private torrent"),
    ("Esc   Q", "Go back or quit"),
)


def clean(value):
    """Keep terminal controls, bidi overrides and line breaks out of the display."""
    return "".join(c if c.isprintable() else " " for c in str(value))


def width(char):
    return 0 if unicodedata.combining(char) else 2 if unicodedata.east_asian_width(char) in "WF" else 1


def fit(value, cells, tail=False):
    """Fit text in terminal columns, counting wide glyphs and combining marks."""
    text = clean(value)
    if cells <= 0:
        return ""
    if text.isascii():
        if len(text) <= cells:
            return text
        return ("…" + text[-(cells - 1):] if tail and cells > 1 else text[:cells - 1] + "…")
    if sum(map(width, text)) <= cells:
        return text
    out = []
    left = cells - 1
    for c in reversed(text) if tail else text:
        left -= width(c)
        if left < 0:
            break
        out.append(c)
    return "…" + "".join(reversed(out)) if tail else "".join(out) + "…"


def size(count):
    if count is None:
        return "—"
    for unit in ("B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"):
        if count < 1024 or unit == "EiB":
            return f"{count:.0f} {unit}" if count >= 100 or unit == "B" else f"{count:.1f} {unit}"
        count /= 1024


def destination(app):
    if not app.info:
        return "…"
    path = Path(app.info["downloads"])
    home = Path.home()
    return str(Path("~") / path.relative_to(home)) if path.is_relative_to(home) else str(path)


def worker_note(app):
    if app.info.get("external"):
        return "Queues only. Start a separate worker to download."
    return "Starts the worker for all ready transfers."


def timing(job, speed):
    if not speed:
        return ""
    rate = size(speed) + "/s"
    total = job.get("total")
    if not total or total <= job["downloaded"]:
        return rate
    seconds = max(1, round((total - job["downloaded"]) / speed))
    if seconds < 60:
        eta = f"{seconds}s"
    elif seconds < 3600:
        eta = f"{seconds // 60}m {seconds % 60}s"
    else:
        eta = f"{seconds // 3600}h {(seconds // 60) % 60}m"
    return f"{rate}  ·  {eta} left"


def source_kind(text):
    if text.lower().startswith(("http://", "https://")):
        return "file"
    if text.lower().startswith("magnet:?") or re.fullmatch("[0-9a-fA-F]{40}", text):
        return "folder"
    if torrent_path(text) is not None:
        return "local"
    return None


def suggested(text):
    """Never put the query string, tracker addresses or a passkey in the name."""
    local = torrent_path(text)
    url = urlsplit(text)
    if local is not None:
        name = local.stem
    elif url.scheme == "magnet":
        name = parse_qs(url.query).get("dn", [""])[0]
    elif url.scheme:
        name = unquote(url.path.rsplit("/", 1)[-1])
    else:
        name = text
    name = re.sub(r'[\\/:*?"<>|]', "_", clean(name)).strip(" .")
    return name.encode()[:180].decode(errors="ignore") or "download"


class Editor:
    def __init__(self, text=""):
        self.text = text
        self.at = len(text)

    def insert(self, value):
        if len(self.text) + len(value) > 32768:
            return False
        self.text = self.text[:self.at] + value + self.text[self.at:]
        self.at += len(value)
        return True

    def key(self, key):
        if key in (curses.KEY_BACKSPACE, "\b", "\x7f") and self.at:
            self.at -= 1
            self.text = self.text[:self.at] + self.text[self.at + 1:]
        elif key == curses.KEY_DC:
            self.text = self.text[:self.at] + self.text[self.at + 1:]
        elif key in (curses.KEY_HOME, "\x01"):
            self.at = 0
        elif key in (curses.KEY_END, "\x05"):
            self.at = len(self.text)
        elif key == curses.KEY_LEFT:
            self.at = max(0, self.at - 1)
        elif key == curses.KEY_RIGHT:
            self.at = min(len(self.text), self.at + 1)
        elif key == "\x15":
            self.__init__()
        elif isinstance(key, str) and key.isprintable():
            return self.insert(key)
        return True


class Terminal:
    """Only the UI thread owns the model. The worker threads return plain data."""

    def __init__(self, engine):
        self.engine = engine
        self.responses = queue.SimpleQueue()
        self.pending = {}
        self.tab = 0
        self.positions = [0, 0, 0]
        self.page_size = 8
        self.mode = "query"
        self.help_return = ""
        self.marked = set()
        self.added = {}  # selection -> confirmed basename for this result set
        self.batch = []
        self.batch_done = 0
        self.batch_failed = {}
        self.stop_batch = False
        self.editor = Editor()
        self.menu_at = 0
        self.quitting = False
        self.info = {}
        self.enabled = set()
        self.jobs = []
        self.samples = {}
        self.speeds = {}
        self.worker = "…"
        self.config = {}
        self.next_poll = 0
        self.query = ""
        self.sort = "best"
        self.category = "all"
        self.searched = None
        self.active_search = None
        self.cursors = {}
        self.results = []
        self.sources = []
        self.draft = {}
        self.submitted = None
        self.notice = ""
        self.error = False

    def tell(self, message="", error=False):
        self.notice, self.error = message, error

    def request(self, action, data=None):
        slot = action if action in ("info", "queue", "search") else "change"
        if slot in self.pending:
            self.tell("Please wait for the current operation.")
            return False
        payload = data or {}
        self.pending[slot] = action

        def work():
            try:
                if action == "add_file":
                    value = self.engine.add_file(payload)
                else:
                    value = self.engine.request(action, payload)
            except RuntimeError as e:
                self.responses.put((slot, action, payload, None, str(e)))
            except Exception:
                self.responses.put((slot, action, payload, None, "Engine request failed."))
            else:
                self.responses.put((slot, action, payload, value, None))

        threading.Thread(target=work, daemon=True).start()
        return True

    def tick(self):
        while not self.responses.empty():
            slot, action, payload, value, error = self.responses.get()
            del self.pending[slot]
            if action == "search" and payload is not self.active_search:
                continue
            if action == "select" and self.mode == "adding":
                self.batch_response(payload, value, error)
                continue
            if action == "select" and not error and payload["search"] is self.searched:
                self.added[payload["selection"]] = payload["filename"]
                self.marked.discard(payload["selection"])
            if action in ("select", "add", "add_file"):
                if self.mode == "filename" and self.editor is self.submitted and error is None:
                    self.dismiss()
                self.submitted = None
            if error is not None:
                self.tell(error, True)
                continue
            if action == "info":
                self.info = value
                self.defaults()
            elif action == "queue":
                self.update_jobs(value)
            elif action == "search":
                self.searched = payload
                self.results = value["results"]
                self.sources = value["sources"]
                page = payload["page"]
                self.cursors = {p: v for p, v in self.cursors.items() if p <= page}
                for source in self.sources:
                    if source["id"] == "torrentscsv" and source.get("next_cursor") is not None:
                        self.cursors[page + 1] = source["next_cursor"]
                self.positions[0] = 0
                failures = [s for s in self.sources if s.get("error")]
                if failures:
                    self.tell("  ·  ".join(f"{s['id']}  {s['error']}" for s in failures), True)
                elif not self.sources:
                    self.tell("No matching indexers. Change category or indexers.")
            else:
                self.next_poll = 0
                if action in ("select", "add", "add_file"):
                    self.tab = 1
                    self.jobs = [value] + [j for j in self.jobs if j["id"] != value["id"]]
                    self.positions[1] = 0
                    self.tell(f"Added job #{value['id']}")
                elif action == "start":
                    self.worker = value["worker"]
                    self.tell(f"Worker {self.worker}")
                else:
                    status = {"pause": "Paused", "resume": "Resumed", "cancel": "Cancelled",
                              "remove": "Removed", "verify": "Verified"}
                    self.tell(f"{status[action]} job #{payload['id']}")
                if value.get("warning"):
                    self.tell(value["warning"], True)
        now = time.monotonic()
        if now >= self.next_poll and "queue" not in self.pending:
            self.next_poll = now + 1
            self.request("queue")

    def update_jobs(self, value):
        previous = self.selected(1)
        self.worker = value["worker"]
        self.config = value.get("config") or {}
        # Keep active work above history while preserving focus by job ID.
        self.jobs = sorted(value["jobs"], key=lambda j: (
            not (j["active"] or j["state"] == "queued"), -j["id"]))
        now = time.monotonic()
        samples = {}
        self.speeds.clear()
        for job in self.jobs:
            if job["state"] != "running":
                continue
            key, have = job["id"], job["downloaded"]
            window = [(t, n) for t, n in self.samples.get(key, [])
                      if t >= now - 6 and n <= have]
            samples[key] = window + [(now, have)]
            if window and now - window[0][0] >= 0.5:
                self.speeds[key] = (have - window[0][1]) / (now - window[0][0])
        self.samples = samples
        if previous:
            self.positions[1] = next(
                (i for i, job in enumerate(self.jobs) if job["id"] == previous["id"]),
                max(0, min(self.positions[1], len(self.jobs) - 1)),
            )

    @property
    def indexers(self):
        return [p for p in self.info.get("indexers", []) if not p.get("adult")]

    def defaults(self):
        self.enabled = {p["id"] for p in self.indexers if p.get("enabled_by_default")}

    def rows(self, tab):
        return (self.results, self.jobs, self.indexers)[tab]

    def selected(self, tab):
        rows = self.rows(tab)
        at = self.positions[tab]
        return rows[at] if at < len(rows) else None

    def invalidate(self):
        # Selecting a result reruns its original request. Once an indexer has
        # been disabled, neither cached nor in-flight results may contact it.
        self.searched = None
        self.active_search = None
        self.cursors.clear()
        self.marked.clear()
        self.added.clear()
        self.results = []
        self.sources = []
        self.positions[0] = 0

    def edit(self, kind, text=""):
        self.mode = kind
        self.editor = Editor(text)
        self.tell()

    def search(self, page=1):
        if not self.query or page < 1:
            return
        if not self.info:
            self.tell("Indexers unavailable. Wait for loading or retry.", True)
            if "info" not in self.pending:
                self.request("info")
            return
        if not self.enabled:
            self.tell("Select at least one indexer with Space.", True)
            self.tab = 2
            return
        ids = [p["id"] for p in self.indexers if p["id"] in self.enabled]
        params = dict(query=self.query, sort=self.sort, category=self.category, page=page, indexers=ids)
        if page > 1 and page in self.cursors:
            params["after"] = self.cursors[page]
        if self.request("search", params):
            self.active_search = params
            self.marked.clear()
            self.added.clear()
            if page == 1:
                self.cursors.clear()
            self.tell()
            self.results = []
            self.sources = []
            self.searched = None
            self.positions[0] = self.tab = 0

    def available(self, row):
        if not self.searched or not self.enabled or set(self.searched["indexers"]) != self.enabled:
            self.tell("The indexers have changed. Search again.", True)
            return False
        if not row.get("available", True):
            self.tell("No download source is available for this result.", True)
            return False
        if row["selection"] in self.added:
            self.tell("Already added. See Transfers.")
            return False
        return True

    def choose(self, row):
        if not self.available(row):
            return
        self.draft = dict(selection=row["selection"], search=self.searched)
        self.kind = "file" if row.get("direct") else "folder"
        self.prompt = row.get("warning") or row["name"]
        self.edit("filename", row["filename"])

    def review_batch(self):
        if "change" in self.pending:
            self.tell("Wait for the current operation.")
            return
        if not self.marked:
            self.choose(self.selected(0))
            return
        batch = []
        names = {name.casefold() for name in self.added.values()}
        names.update(Path(job["output"]).name.casefold() for job in self.jobs)
        seen = set()
        for row in self.results:
            token = row["selection"]
            if token not in self.marked or token in seen:
                continue
            if not self.available(row):
                return
            seen.add(token)
            # Engine-suggested basenames already account for platform rules.
            # Give equal names distinct suffixes before the final extension.
            name = row["filename"]
            stem, ext = os.path.splitext(name)
            n = 1
            while name.casefold() in names:
                n += 1
                name = f"{stem} ({n}){ext}"
            names.add(name.casefold())
            batch.append(dict(search=self.searched, selection=token, filename=name))
        if not batch or seen != self.marked:
            self.tell("Results changed. Mark your choices again.", True)
            self.marked.clear()
            return
        self.batch = batch
        self.batch_done = self.menu_at = 0
        self.batch_failed.clear()
        self.batch_warning = None
        self.stop_batch = False
        self.mode = "batch"

    def batch_response(self, payload, value, error):
        # Process one response at a time on the UI thread. Each selection
        # replays the exact search, including its indexers, sort and cursor.
        token = payload["selection"]
        self.batch_done += 1
        self.next_poll = 0
        if error is None:
            self.marked.discard(token)
            self.added[token] = payload["filename"]
            self.batch_warning = value.get("warning") or self.batch_warning
        else:
            self.batch_failed[token] = error
        if self.batch_done < len(self.batch) and not self.stop_batch:
            self.menu_at = self.batch_done
            self.request("select", self.batch[self.batch_done])
            return
        count = self.batch_done - len(self.batch_failed)
        if self.marked:
            self.mode = "report"
            self.menu_at = next(i for i, item in enumerate(self.batch)
                                if item["selection"] in self.marked)
        else:
            self.dismiss()
            self.tab = 1
            self.tell(f"Added {count} downloads")
        if self.batch_warning:
            self.tell(self.batch_warning, True)

    def paste(self, value):
        if not value or not value.isprintable():
            self.tell("Paste one line without control characters.", True)
            return
        if self.editor is self.submitted:
            return
        if not self.mode or (self.mode == "query" and source_kind(value)):
            self.edit("source" if source_kind(value) else "query")
        if self.mode in ("query", "source", "filename") and not self.editor.insert(value):
            self.tell("Input too long.", True)

    def submit(self):
        text = self.editor.text.strip()
        if not text and self.mode == "query":
            self.mode = "suggestions"
            self.menu_at = 0
            self.tell()
            return
        if not text:
            self.tell("Enter a value first.", True)
            return
        if self.mode == "filename":
            if text in (".", "..") or "/" in text or "\\" in text:
                self.tell("Use a single name without path separators.", True)
                return
            action = "select" if "selection" in self.draft else "add"
            data = dict(self.draft, filename=text)
            if "source" in data and torrent_path(data["source"]) is not None:
                action = "add_file"
                data["confirmed"] = True
            if self.request(action, data):
                self.submitted = self.editor
                self.tell()
            return
        kind = source_kind(text)
        if kind:
            try:
                name = suggested(text)
            except ValueError:
                self.tell("Check the address and try again.", True)
                return
            self.kind = "folder" if kind == "local" else kind
            self.draft = {"source": text}
            self.prompt = {"file": "HTTP download", "folder": "BitTorrent download",
                           "local": f"Local torrent  ·  {text}"}[kind]
            self.edit("filename", name)
        elif self.mode == "source" or resembles_link(text):
            self.tell("Enter an HTTP(S) URL, a magnet or a 40-digit info hash.", True)
        else:
            if "search" in self.pending:
                self.tell("Wait for the current search to finish.")
                return
            self.query = text
            self.dismiss()
            self.search()

    def dismiss(self):
        if self.mode == "help" and self.help_return:
            self.mode, self.help_return = self.help_return, ""
            return
        if self.mode == "suggestions":
            self.mode = "query"
            return
        self.batch = []
        self.batch_failed.clear()
        self.mode = ""
        self.editor = Editor()
        self.draft = {}
        self.tell()

    def transfer_key(self, key):
        if key == "w":
            self.request("start")
            return
        job = self.selected(1)
        if not job:
            return
        state = job["state"]
        action = {"p": "pause", "r": "resume", "x": "cancel", "v": "verify", "d": "remove"}.get(key)
        if key in ENTER:
            action = {"queued": "pause", "running": "pause", "paused": "resume",
                      "failed": "resume", "complete": "verify"}.get(state)
        if not action:
            return
        allowed = {
            "pause": state in ("running", "queued"),
            "resume": state in ("paused", "failed"),
            "cancel": state not in ("complete", "cancelled"),
            "remove": not job.get("active"),
            "verify": state == "complete" and not job.get("active"),
        }
        if not allowed[action]:
            self.tell(f"Cannot {action} this job in its current state.", True)
        elif action in ("cancel", "remove"):
            self.draft = {"id": job["id"]}
            self.prompt = job["output"]
            self.mode = action
        else:
            self.request(action, {"id": job["id"]})

    def move(self, key, at, count):
        steps = {curses.KEY_UP: -1, "k": -1, curses.KEY_DOWN: 1, "j": 1,
                 curses.KEY_NPAGE: self.page_size, curses.KEY_PPAGE: -self.page_size,
                 curses.KEY_HOME: -count, curses.KEY_END: count}
        return max(0, min(count - 1, at + steps.get(key, 0)))

    def key(self, key):
        if self.mode == "adding":
            if key == ESC:
                self.stop_batch = True
            return
        if self.mode == "query":
            if key in ("\t", curses.KEY_BTAB):
                self.dismiss()
                self.tab = 1 if key == "\t" else 2
                return
            if key == curses.KEY_F1 or (key == "?" and not self.editor.text):
                self.help_return = self.mode
                self.mode = "help"
                return
        if key == ESC:
            if self.mode:
                self.dismiss()
            else:
                self.tab = 0
            return
        if self.mode in ("query", "source", "filename"):
            if self.editor is self.submitted:
                return
            if key == "\x10" and self.mode == "filename" and self.kind == "folder" and "source" in self.draft:
                self.draft["private"] = not self.draft.get("private", False)
            elif key in ENTER:
                self.submit()
            elif not self.editor.key(key):
                self.tell("Input too long.", True)
            return
        if isinstance(key, str):
            key = key.lower()
        if self.mode == "help":
            if key in ("q", "?") or key in ENTER:
                self.dismiss()
            return
        if self.mode in ("cancel", "remove"):
            if key == "y" and self.request(self.mode, self.draft):
                self.dismiss()
            elif key == "n" or key in ENTER:
                self.dismiss()
            return
        if self.mode in ("batch", "report"):
            self.menu_at = self.move(key, self.menu_at, len(self.batch))
            if self.mode == "batch" and (key in ENTER or key == "y"):
                if self.request("select", self.batch[0]):
                    self.mode = "adding"
                    self.menu_at = 0
            elif key in ENTER or key == "n":
                self.dismiss()
            return
        if self.mode == "suggestions":
            self.menu_at = self.move(key, self.menu_at, len(SUGGESTIONS))
            if key in ENTER and "search" not in self.pending:
                self.mode = ""
                self.query = SUGGESTIONS[self.menu_at]
                self.search()
            return
        if self.mode in ("sort", "category"):
            choices = SORTS if self.mode == "sort" else CATEGORIES
            self.menu_at = self.move(key, self.menu_at, len(choices))
            if key in ENTER:
                setattr(self, self.mode, choices[self.menu_at])
                self.dismiss()
                self.search()
            return
        self.tell()
        if key == "q":
            if "change" in self.pending:
                self.tell("Wait for the current operation before quitting.")
            else:
                self.quitting = True
        elif key in ("?", curses.KEY_F1):
            self.mode = "help"
        elif key in ("\t", curses.KEY_RIGHT, curses.KEY_LEFT, curses.KEY_BTAB):
            self.tab = (self.tab + (-1 if key in (curses.KEY_LEFT, curses.KEY_BTAB) else 1)) % 3
        elif key == "t":
            self.tab = 1
        elif key == "i":
            self.tab = 2
        elif key == "a":
            self.edit("source")
        elif key == "/":
            self.tab = 0
            self.edit("query", self.query)
        elif self.tab == 0 and key in ("c", "s", "[", "]") and "search" not in self.pending:
            if key in "[]":
                self.search((self.searched or {}).get("page", 1) + (1 if key == "]" else -1))
            else:
                self.mode = "sort" if key == "s" else "category"
                self.menu_at = (SORTS if key == "s" else CATEGORIES).index(getattr(self, self.mode))
        elif self.tab == 0 and key == " " and self.selected(0):
            row = self.selected(0)
            if self.available(row):
                self.marked.symmetric_difference_update({row["selection"]})
        elif self.tab == 0 and key == "d" and self.selected(0):
            self.review_batch()
        elif self.tab == 2 and key == "d":
            self.defaults()
            self.invalidate()
        elif self.tab == 2 and key == " ":
            row = self.selected(2)
            if row:
                self.enabled.symmetric_difference_update({row["id"]})
                self.invalidate()
        elif self.tab == 1 and (key in ENTER or key in ("p", "r", "x", "v", "d", "w")):
            self.transfer_key(key)
        elif key in ENTER:
            if self.tab == 2:
                self.tab = 0
                if self.query:
                    self.search()
                else:
                    self.edit("query")
            elif self.selected(0):
                self.choose(self.selected(0))
            elif "search" not in self.pending:
                self.edit("query", self.query)
        else:
            self.positions[self.tab] = self.move(key, self.positions[self.tab], len(self.rows(self.tab)))


def palette():
    bold = curses.A_BOLD
    colors = dict(accent=bold, brand=bold | curses.A_REVERSE, good=bold, warn=bold,
                  dim=curses.A_DIM, selected=curses.A_REVERSE, title=bold)
    if curses.has_colors() and curses.COLORS >= 8 and curses.COLOR_PAIRS >= 7:
        background = curses.COLOR_BLACK
        try:
            curses.use_default_colors()
            background = -1
        except curses.error:
            pass
        for n, (style, fg, bg) in enumerate([
            ("accent", 6, background), ("good", 2, background), ("warn", 3, background),
            ("brand", 0, 2), ("selected", 0, 6),
        ], 1):
            curses.init_pair(n, fg, bg)
            colors[style] = curses.color_pair(n) | (bold if style != "selected" else 0)
        if curses.COLORS >= 256 and curses.COLOR_PAIRS > 16:
            for n, (style, fg, bg) in enumerate([
                ("accent", 147, background), ("brand", 17, 147),
                ("selected", 231, 61), ("good", 121, background),
                ("dim", 246, background), ("warn", 215, background),
                ("sky0", 183, background), ("sky1", 147, background),
                ("sky2", 111, background), ("sky3", 81, background),
                ("sky4", 87, background),
            ], 6):
                curses.init_pair(n, fg, bg)
                colors[style] = curses.color_pair(n)
    return colors


class Screen:
    def __init__(self, win, colors):
        self.win, self.colors = win, colors

    def put(self, y, x, text, style="", n=None, tail=False):
        if not (0 <= y < self.h and 0 <= x < self.w):
            return
        n = min(n if n is not None else self.w, self.w - x)
        try:
            self.win.addstr(y, x, fit(text, n, tail), self.colors.get(style, 0))
        except (curses.error, UnicodeError):
            pass  # Terminal resized between reading its dimensions and drawing.

    def draw(self, app):
        self.h, columns = self.win.getmaxyx()
        self.w = columns - 1  # Never wrap the final cell into the next row.
        self.cursor = None
        self.win.erase()
        if self.w < 45 or self.h < 16:
            self.put(0, 0, "MGL   Resize to 46 × 16 or larger.", "accent")
            self.put(2, 0, "Q  Quit", "dim")
            self.win.refresh()
            return False
        if app.tab == 0 and app.mode == "query" and not app.query:
            self.landing(app)
            return self.finish()
        self.put(0, 1, " MGL ", "brand")
        x = 8
        for n, title in enumerate(TABS):
            self.put(0, x, f" {title} ", "selected" if app.tab == n else "title")
            x += len(title) + 3
        if self.w >= 60:
            tag = "offline" if app.config.get("offline") else app.worker
            self.put(0, self.w - 18, f"Worker  {tag}", "good" if tag == "running" else "dim")
        self.rule(1)
        app.page_size = self.h - 12
        if app.tab == 0:
            self.search(app)
        elif app.tab == 1:
            self.transfers(app)
        else:
            self.indexers(app)
        self.rule(self.h - 4)
        if app.mode and not (app.mode == "query" and app.tab == 0 and not app.query):
            self.dialog(app)
        working = app.pending.get("change")
        if not working and "search" in app.pending:
            working = "search"
        if working and not app.notice:
            spin = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"[int(time.monotonic() * 10) % 10]
            self.put(self.h - 3, 2, f"{spin}  {working.capitalize()} in progress…", "accent")
        else:
            self.put(self.h - 3, 2, app.notice or self.context,
                     "warn" if app.error else "good" if app.notice else "dim")
        self.put(self.h - 2, 2, self.hints, "title")
        self.put(self.h - 1, 2, self.keys, "accent")
        return self.finish()

    def finish(self):
        try:
            curses.curs_set(int(bool(self.cursor)))
            if self.cursor:
                self.win.move(*self.cursor)
        except curses.error:
            pass
        self.win.refresh()
        return True

    def center(self, y, text, style=""):
        text = fit(text, self.w - 2)
        self.put(y, (self.w - sum(map(width, text))) // 2, text, style)

    def landing(self, app):
        logo = (
            "███╗   ███╗  ██████╗  ██╗     ",
            "████╗ ████║ ██╔════╝  ██║     ",
            "██╔████╔██║ ██║  ███╗ ██║     ",
            "██║╚██╔╝██║ ██║   ██║ ██║     ",
            "██║ ╚═╝ ██║ ╚██████╔╝ ███████╗",
            "╚═╝     ╚═╝  ╚═════╝  ╚══════╝",
        )
        y = max(0, (self.h - 18) // 2)
        for i, line in enumerate(logo):
            style = "sky" + str(min(4, i))
            self.center(y + i, line, style if style in self.colors else "accent")
        y += 7 if self.h >= 20 else 6
        self.center(y, "Search indexes and manage downloads", "title")
        status = ("Offline mode" if app.config.get("offline") else
                  f"{len(app.enabled)} indexers" if app.info else "Loading indexers…")
        active = sum(j.get("active", False) for j in app.jobs)
        self.center(y + 1, f"{status}   ·   {active} active   ·   {len(app.jobs)} transfers",
                    "warn" if app.config.get("offline") else "dim")
        y += 3 if self.h >= 18 else 2
        span = min(70, self.w - 4)
        x = (self.w - span) // 2
        self.put(y, x, "╭─ Search " + "─" * (span - 11) + "╮", "accent")
        self.put(y + 1, x, "│ ❯", "accent")
        self.put(y + 1, x + span - 1, "│", "accent")
        hint = ("Find a title, paste a link or drop a .torrent" if span >= 53
                else "Title, link, hash or .torrent")
        self.input(app.editor, y + 1, x + 4, span - 6, hint)
        self.put(y + 2, x, "╰" + "─" * (span - 2) + "╯", "accent")
        self.center(y + 4, "Enter  Search or browse   ·   Tab  Transfers", "title")
        self.center(y + 5, "⇧ Tab  Indexers   ·   ?  Keys   ·   ^C  Quit", "accent")
        if app.notice:
            self.center(self.h - 1, app.notice, "warn" if app.error else "good")
        elif self.h >= 22:
            self.center(self.h - 2, f"Save to  {destination(app)}", "dim")

    def rule(self, y):
        self.put(y, 1, "─" * (self.w - 2), "dim")

    def table(self, app, label, columns, row_data):
        """Columns are (caption, minimum screen width, column width)."""
        rows = app.rows(app.tab)
        at = app.positions[app.tab]
        offset = min(max(0, at - app.page_size // 2), max(0, len(rows) - app.page_size))
        right = self.w - 1
        positions = []
        for i, (heading, minimum, n) in reversed(list(enumerate(columns))):
            if self.w >= minimum:
                right -= n
                positions.append((i, right, n))
                self.put(5, right, heading.rjust(n), "dim", n)
                right -= 2
        self.put(5, 3, label, "dim", right - 3)
        for y, row in enumerate(rows[offset:offset + app.page_size], 6):
            name, values = row_data(row)
            active = offset + y - 6 == at
            style = "selected" if active else ""
            if active:
                self.put(y, 1, " " * (self.w - 1), style)
                self.put(y, 1, "›", style)
            self.put(y, 3, name, style, right - 3)
            for i, x, n in positions:
                value, color = values[i]
                self.put(y, x, str(value).rjust(n), style or color, n)
        if rows:
            self.put(self.h - 6, 2, f"{at + 1}/{len(rows)}", "accent")
        return app.selected(app.tab)

    def search(self, app):
        self.context = "Enter  Open selection     [ ]  Change page"
        self.hints = "/ Search   A Add   S Sort   C Category   I Indexers"
        self.keys = "Tab Switch   T Transfers   ? Help   Q Quit"
        page = (app.searched or {}).get("page", 1)
        self.put(2, 2, " / ", "brand")
        self.put(2, 7, app.query or "Search titles or paste a link", "title" if app.query else "dim")
        summary = f"{app.category.title()}   ·   {app.sort.title()}   ·   {len(app.enabled)} indexers   ·   Page {page}"
        self.put(3, 2, summary, "accent")
        if not app.results:
            mid = self.h // 2
            if "search" in app.pending:
                main, sub = "Searching…", "You can switch views while you wait."
            elif app.searched:
                main, sub = "No results", "Try a shorter query or other indexers."
            else:
                if self.h >= 21:
                    for y, line in enumerate(("╭┬╮  ╭─╴  ╷  ", "│││  │ ┐  │  ", "╵ ╵  ╰─╯  ╰──"), mid - 3):
                        self.put(y, (self.w - len(line)) // 2, line, "good")
                    mid += 1
                main, sub = "Find a download", "Enter  Browse suggested searches" if app.mode == "query" else "/  Search indexers    A  Add a link"
                self.context = f"Save to  {destination(app)}"
            self.put(mid, (self.w - len(main)) // 2, main, "title")
            self.put(mid + 2, (self.w - len(sub)) // 2, sub, "accent")
            return

        self.context = f"{len(app.marked)} marked  ·  Space Mark   D Download   Enter Rename"
        self.hints = "/ Search   A Add   S Sort   C Category   [ ] Pages"
        def data(r):
            token = r["selection"]
            mark = "✓" if token in app.added else "●" if token in app.marked else "○"
            return f"{mark} {r['name']}", [
                (r.get("provider", ""), "dim"), (size(r.get("size_bytes")), ""),
                (r.get("seeders") if r.get("seeders") is not None else "—", "good"),
                (r.get("leechers") if r.get("leechers") is not None else "—", "dim"),
            ]

        row = self.table(app, "TITLE", (("INDEXER", 78, 14), ("SIZE", 0, 9),
                                         ("SEEDS", 0, 6), ("LEECH", 61, 6)), data)
        detail = "File" if row.get("direct") else "Torrent"
        if not row.get("available", True):
            detail = "Unavailable"
        self.put(self.h - 6, 14, f"{detail}  ·  {row['provider']}  ·  {row.get('policy', '')}", "dim")
        self.put(self.h - 5, 2, row.get("warning") or row["name"], "warn" if row.get("warning") else "title")

    def transfers(self, app):
        self.hints = "P Pause  R Resume  X Cancel  V Verify  D Remove"
        self.keys = "A Add   W Start   / Search   ? Help   Q Quit"
        self.context = "Enter  Pause, resume, retry or verify the selected job"
        active = sum(bool(j.get("active")) for j in app.jobs)
        done = sum(j["state"] == "complete" for j in app.jobs)
        self.put(2, 2, f"{active} active   ·   {done} complete   ·   {len(app.jobs)} total", "title")
        self.put(3, 2, f"Worker {app.worker}    {destination(app)}", "dim")
        if not app.jobs:
            self.put(7, 3, "No transfers yet.", "title")
            self.put(9, 3, "A  Add a link     /  Search indexers", "accent")
            return

        def data(j):
            state = j["state"]
            total = j.get("total")
            have = j.get("downloaded", 0)
            progress = min(100, int(100 * have / total)) if total else None
            if state == "complete":
                progress = 100
            meter = "—" if progress is None else f"{progress}%"
            if self.w >= 87 and progress is not None:
                meter = "━" * (progress // 10) + "·" * (10 - progress // 10) + " " + meter
            color = {"complete": "good", "failed": "warn", "running": "accent"}.get(state, "dim")
            speed = app.speeds.get(j["id"])
            rate = size(speed) + "/s" if speed else "—"
            return Path(j["output"]).name, [(meter, color), (size(have), ""),
                                             (rate, "good"), (state, color)]

        job = self.table(app, "OUTPUT", [("PROGRESS", 0, 15 if self.w >= 87 else 8),
                                          ("SAVED", 60, 10), ("RATE", 88, 13), ("STATE", 0, 10)], data)
        details = f"#{job['id']}  {job['protocol']}   {size(job['downloaded'])} / {size(job.get('total'))}"
        rate = timing(job, app.speeds.get(job["id"]))
        if rate:
            self.context = rate
        self.put(self.h - 6, 14, details, "dim")
        self.put(self.h - 5, 2, job.get("error") or job["output"], "warn" if job.get("error") else "title")

    def indexers(self, app):
        self.hints = "Space Toggle   D Defaults   Enter Search"
        self.keys = "Tab Switch   T Transfers   ? Help   Q Quit"
        self.context = "Changes apply to your next search."
        self.put(2, 2, f"{len(app.enabled)} enabled   ·   {len(app.indexers)} available", "title")
        self.put(3, 2, "Only enabled indexers receive your search.", "dim")
        statuses = {s["id"]: s for s in app.sources}

        def data(r):
            status = statuses.get(r["id"], {})
            label = status.get("error") or status.get("count", "—")
            return r.get("name") or r["id"], [
                (label, "warn" if status.get("error") else "dim"),
                ("on", "good") if r["id"] in app.enabled else ("off", "dim"),
            ]

        row = self.table(app, "INDEXER", [("LAST SEARCH", 54, 12), ("USE", 0, 5)], data)
        if row:
            self.put(self.h - 6, 14, row["id"], "dim")
            self.put(self.h - 5, 2, row.get("warning") or "   ".join(row.get("categories", [])),
                     "warn" if row.get("warning") else "title")

    def input(self, editor, y, x, cells, placeholder=""):
        before = fit(editor.text[:editor.at], cells - 2, tail=True)
        value = before + editor.text[editor.at:]
        self.put(y, x, value or placeholder, "title" if value else "dim", cells)
        self.cursor = (y, x + sum(map(width, before)))

    def batch_dialog(self, app):
        count = len(app.batch)
        added = app.batch_done - len(app.batch_failed)
        title = {"batch": f"Review {count} downloads",
                 "adding": f"Adding {app.batch_done + 1} of {count}",
                 "report": f"{added} added   ·   {count - added} not added"}[app.mode]
        self.put(2, 2, " " + title + " ", "brand")
        self.put(3, 2, f"Save in  {destination(app)}", "dim")
        self.put(5, 3, "NAME", "dim")
        self.put(5, self.w - 12, "STATUS", "dim")
        at = app.menu_at
        offset = min(max(0, at - app.page_size // 2), max(0, count - app.page_size))
        items = app.batch[offset:offset + app.page_size]
        for n, item in enumerate(items, offset):
            y = 6 + n - offset
            if n < app.batch_done:
                state = "failed" if item["selection"] in app.batch_failed else "added"
            elif app.mode == "report":
                state = "skipped"
            else:
                state = "adding" if app.mode == "adding" and n == at else "pending"
            selected = n == at
            if selected:
                self.put(y, 1, " " * (self.w - 1), "selected")
            style = "selected" if selected else ""
            self.put(y, 3, item["filename"], style, self.w - 17)
            color = {"failed": "warn", "added": "good"}.get(state, "dim")
            self.put(y, self.w - 12, state, style or color)
        item = app.batch[at]
        row = next(r for r in app.results if r["selection"] == item["selection"])
        issue = app.batch_failed.get(item["selection"]) or row.get("warning")
        kind = "File" if row.get("direct") else "Torrent"
        self.put(self.h - 6, 2, f"{at + 1}/{count}   {kind}   {row['provider']}   {size(row.get('size_bytes'))}", "accent")
        self.put(self.h - 5, 2, issue or row["name"], "warn" if issue else "title")
        self.context = worker_note(app)
        self.hints = "Enter Confirm downloads   Esc Back"
        self.keys = "↑ ↓ Review names"
        if app.mode == "adding":
            self.hints = "Stopping after this item…" if app.stop_batch else "Esc Stop after this item"
            self.keys = ""
        if app.mode == "report":
            self.context = "Unfinished items stay marked for retry."
            self.hints = "Enter Back to results"
            self.keys = "↑ ↓ Review outcomes"

    def dialog(self, app):
        mode = app.mode
        if mode in ("batch", "adding", "report"):
            for y in range(2, self.h - 4):
                self.put(y, 1, " " * (self.w - 1))
            self.batch_dialog(app)
            return
        options = {"sort": SORTS, "category": CATEGORIES, "suggestions": SUGGESTIONS}.get(mode)
        length = len(HELP) + 2 if mode == "help" else len(options) + 2 if options else 6
        left = max(0, (self.w - 70) // 2)
        top = max(1, (self.h - length - 3) // 2)
        span = self.w - left * 2
        for y in range(2, self.h - 3):
            self.put(y, 0, " " * self.w)
        if top >= 2:
            self.put(top - 1, left, "╭" + "─" * (span - 2) + "╮", "accent")
            for y in range(top, top + length):
                self.put(y, left, "│", "accent")
                self.put(y, left + span - 1, "│", "accent")
            self.put(top + length, left, "╰" + "─" * (span - 2) + "╯", "accent")
        x = left + 2
        self.context, self.hints, self.keys = "", "Enter Confirm", "Esc Back"
        if mode == "help":
            self.put(top, x, " Keyboard guide ", "brand")
            for y, (key, description) in enumerate(HELP, top + 1):
                self.put(y, x, key, "accent")
                self.put(y, x + 13, description, n=span - 15)
            self.hints = "Esc Close"
            self.keys = ""
        elif options:
            title = "Suggested searches" if mode == "suggestions" else mode.title()
            self.put(top, x, f" {title} ", "brand")
            for i, label in enumerate(options):
                self.put(top + i + 1, x, f" {label.title():<35} ", "selected" if i == app.menu_at else "")
            self.hints = "↑ ↓ Choose   Enter Search"
        elif mode in ("cancel", "remove"):
            self.put(top, x, f" {mode.title()} job #{app.draft['id']}? ", "brand")
            self.put(top + 2, x, app.prompt, n=span - 4, tail=True)
            self.put(top + 4, x, "Partial downloads may be discarded.", "warn")
            self.hints = "Y Confirm   N Keep"
        else:
            title = {"query": "Search", "source": "URL, magnet, info hash or .torrent",
                     "filename": f"Download {getattr(app, 'kind', '')}"}[mode]
            self.put(top, x, f" {title} ", "brand")
            if mode == "filename":
                self.put(top + 1, x, app.prompt, "title", span - 4)
                self.put(top + 4, x, f"Save in  {destination(app)}", "dim", span - 4)
                self.context = worker_note(app)
                self.hints = "Enter Download   Ctrl+U Clear name"
                if app.kind == "folder" and "source" in app.draft:
                    private = "on" if app.draft.get("private") else "off"
                    self.keys = f"Ctrl+P Private {private}   Esc Back"
            else:
                self.hints = "Enter Search   Ctrl+U Clear" if mode == "query" else "Enter Review   Ctrl+U Clear"
            edit = app.editor
            if edit is app.submitted:
                self.put(top + 2, x, edit.text, "accent", span - 4)
                self.hints = "Waiting for the engine…"
                self.keys = "Esc Hide   Request continues"
                return
            self.put(top + 2, x, "›", "accent")
            self.input(edit, top + 2, x + 2, span - 6)


def _read(win):
    """Separate bracketed paste from commands. Never treat pasted newlines as Enter."""
    key = win.get_wch()
    if key != ESC:
        return key
    win.nodelay(True)
    try:
        for expected in "[200~":
            actual = win.get_wch()
            if actual != expected:
                curses.unget_wch(actual)
                return ESC
    except curses.error:
        return ESC
    finally:
        win.timeout(100)
    win.keypad(False)
    win.timeout(1000)
    try:
        text, suffix = [], ""
        while True:
            try:
                ch = win.get_wch()
            except curses.error:
                return ("paste", "")
            if not isinstance(ch, str):
                continue
            suffix = suffix[-5:] + ch
            if len(text) <= 32774:
                text.append(ch)
            if suffix == "\x1b[201~":
                return ("paste", "".join(text[:-6]).strip() if len(text) <= 32774 else "")
    finally:
        win.keypad(True)
        win.timeout(100)


def _main(win, engine):
    win.keypad(True)
    win.timeout(100)
    if hasattr(curses, "set_escdelay"):
        curses.set_escdelay(25)
    screen = Screen(win, palette())
    app = Terminal(engine)
    app.request("info")
    while not app.quitting:
        app.tick()
        normal = screen.draw(app)
        try:
            key = _read(win)
        except (curses.error, UnicodeError):
            continue
        if not normal:
            if key in ("q", "Q"):
                break
        elif isinstance(key, tuple):
            app.paste(key[1])
        elif key != curses.KEY_RESIZE:
            app.key(key)


def run(engine):
    """Run in the foreground. The shared launcher closes the engine on exit."""
    import sys
    try:
        if os.environ.get("TERM") != "dumb":
            sys.stdout.write("\x1b[?2004h")
            sys.stdout.flush()
        curses.wrapper(_main, engine)
    except curses.error:
        raise RuntimeError("Check TERM and run mgl tui in an interactive UTF-8 terminal.") from None
    finally:
        if os.environ.get("TERM") != "dumb":
            sys.stdout.write("\x1b[?2004l")
            sys.stdout.flush()
