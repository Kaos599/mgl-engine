"""Local, synchronous bridge to mgl. The engine owns all queue state."""

import base64
import json
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import subprocess
import tempfile
import threading
import unicodedata
from urllib.parse import parse_qsl, unquote, urlsplit


_CATEGORIES = {"all", "movies", "tv", "anime", "music", "apps", "games", "books", "other"}
_SORTS = {"best", "seeders", "newest", "size", "name"}
_STATES = {"queued", "running", "complete", "cancelled", "failed", "paused"}
_BAD_FILE = re.compile(r'[<>:"/\\|?*]')
_DEVICE = re.compile(r"(?i)(?:con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³]|conin\$|conout\$) *(?:\.|$)")
_LINK = re.compile(r"(?i)(?:[a-z][a-z0-9+.-]{0,20}://|magnet:|www\.)\S*")
_ERRORS = {
    "busy": "Another worker owns the queue.",
    "missing": "The job or selected result is no longer available.",
    "invalid_state": "The queue or job is not ready for this action.",
    "conflict": "This destination is already reserved.",
    "invalid_input": "Check the source and download name.",
    "integrity": "The downloaded bytes failed verification.",
    "io": "Check the storage location and permissions.",
    "database": "The engine could not open or update the queue.",
    "unsupported": "The engine cannot read this queue or protocol.",
    "blocked": "The indexer refused the request.",
    "timeout": "The indexer timed out.",
    "network": "The indexer did not respond.",
    "parse": "The engine could not read this result.",
}


def _require(condition, message="Invalid request."):
    if not condition:
        raise RuntimeError(message)


def _valid_text(value, maximum):
    return (isinstance(value, str) and 0 < len(value) <= maximum
            and value.strip() and not any(unicodedata.category(c).startswith("C") for c in value))


def _visible(value):
    """Keep URLs, embedded bidirectional overrides and line breaks out of UI text."""
    if not isinstance(value, str):
        return ""
    text = "".join(c for c in value if not unicodedata.category(c).startswith("C"))
    return " ".join(_LINK.sub("[link]", text).split())[:512]


def _filename(name):
    message = "Use a single file or folder name without paths or reserved characters."
    _require(_valid_text(name, 200) and len(name.encode()) <= 200, message)
    _require(name == name.strip() and not name.startswith(".") and not name.endswith("."), message)
    _require(not (_BAD_FILE.search(name) or _DEVICE.match(name)), message)
    return name


def _suggest(name, provider):
    suffix = {"gutenberg": ".epub", "librivox": ".zip"}.get(provider, "")
    stem = _BAD_FILE.sub("_", name).strip(" .")
    if suffix and stem.lower().endswith(suffix):
        stem = stem[:-len(suffix)]
    stem = stem.encode()[:180].decode(errors="ignore").strip(" .")
    if not stem or _DEVICE.match(stem):
        stem = "download"
    return stem + suffix


def resembles_link(text):
    # Don't disclose a pasted or embedded path, URL, hash or magnet to a
    # search engine, even when a terminal wrapped it in shell quotes.
    text = unquote(unquote(text))
    return bool(re.search(
        r"(?i)(?:\b(?:https?|magnet|file)\s*[:/?\\]|://|\bwww\.|\burn:btih:|"
        r"\b[a-z0-9.-]+\.[a-z]{2,}(?:[/?#:])|\b[0-9a-f]{40}\b|"
        r"\.torrent\b|\\|^/|/\S|\S/|\b[a-z]:\S)", text.strip()))


def torrent_path(text):
    """Recognize a local metadata path without opening it or running a shell."""
    if not _valid_text(text, 8192):
        return None
    value = text.strip()
    if value[0] in {"'", '"'}:
        if value[-1] != value[0]:
            return None
        value = value[1:-1]
    elif os.name == "posix":
        value = value.replace("\\ ", " ")
    if value.startswith(("//", "\\\\")) or "://" in value:
        return None
    if ":" in value and not (os.name == "nt" and re.match(r"^[a-zA-Z]:[/\\][^:]*$", value)):
        return None
    path = Path(value)
    if path.suffix.lower() != ".torrent":
        return None
    try:
        return path.expanduser()
    except RuntimeError:
        return None


def _source(value):
    message = "Enter an HTTP or HTTPS URL, a magnet link or a v1 torrent hash."
    _require(_valid_text(value, 8192) and not any(c.isspace() for c in value), message)
    if re.fullmatch(r"[a-fA-F0-9]{40}", value):
        _require(int(value, 16), message)
        return "add"
    try:
        url = urlsplit(value)
        if value.lower().startswith("magnet:?"):
            _require(not url.fragment, message)
            hashes = set()
            for key, topic in parse_qsl(url.query, max_num_fields=256):
                if not re.fullmatch(r"(?i)xt(?:\.[0-9]+)?", key):
                    continue
                if topic.lower().startswith("urn:btmh:"):
                    continue
                _require(topic.lower().startswith("urn:btih:"), message)
                digest = topic[9:]
                if re.fullmatch(r"[a-zA-Z2-7]{32}", digest):
                    digest = base64.b32decode(digest.upper()).hex()
                _require(re.fullmatch(r"[a-fA-F0-9]{40}", digest) and int(digest, 16), message)
                hashes.add(digest.lower())
            _require(len(hashes) == 1, message)
            return "add"
        _require(value.lower().startswith(("http://", "https://")) and url.hostname
                 and url.username is None and url.port != 0 and "\\" not in value, message)
        return "download"
    except ValueError:
        raise RuntimeError(message) from None


def _code(value):
    if value is None:
        return None
    return value if isinstance(value, str) and re.fullmatch("[a-z0-9_]{1,40}", value) else "failed"


def _job(row):
    _require(row.get("state") in _STATES and row.get("protocol") in {"torrent", "http"},
             "Unexpected engine response.")
    result = {k: row[k] for k in ("id", "protocol", "state", "active", "priority", "not_before",
                                  "downloaded", "total", "uploaded")}
    result["output"] = _visible(Path(row["output"]).name)
    result["error"] = _code(row.get("error"))
    return result


class Engine:
    def __init__(self, binary: str, state: Path, downloads: Path, external: bool = False):
        try:
            exe = shutil.which(binary)
            _require(exe and (os.name != "nt" or exe.lower().endswith(".exe")),
                     "The mgl executable was not found.")
            state, downloads = Path(state).expanduser(), Path(downloads).expanduser()
            _require(not state.is_symlink() and not downloads.is_symlink(),
                     "Choose real directories for queue state and downloads.")
            state.mkdir(parents=True, exist_ok=True, mode=0o700)
            downloads.mkdir(parents=True, exist_ok=True, mode=0o700)
            self._downloads = downloads.resolve(strict=True)
            self._identity = self._downloads.stat()
            state = state.resolve(strict=True)
            _require(not self._downloads.is_relative_to(state),
                     "Choose a download directory outside the queue state.")
            self._argv = [str(Path(exe).resolve(strict=True)), "--json", "--state-dir", str(state)]
        except (OSError, ValueError):
            raise RuntimeError("Check the engine and directory settings.") from None
        self._external = external
        self._worker = None
        self._lock = threading.RLock()
        self._slots = threading.BoundedSemaphore(4)
        self._closed = False
        self._providers = None
        # Keep configured endpoints and keys out of unrelated child processes.
        self._environment = {k: v for k, v in os.environ.items() if not k.startswith("MGL_TORZNAB_")}
        self._configured = {}
        for key, value in sorted(os.environ.items()):
            if value.strip() and re.fullmatch(r"MGL_TORZNAB_[A-Z0-9_]{1,64}_URL", key):
                name = f"torznab:{key[12:-4].lower()}"
                secret = key[:-3] + "KEY"
                self._configured[name] = {key: value, secret: os.environ.get(secret, "")}

    def _child_env(self, args):
        env = self._environment.copy()
        if args[0] == "search":
            for flag, name in zip(args, args[1:]):
                if flag == "--indexer":
                    env.update(self._configured.get(name, {}))
        return env

    def _call(self, *args, timeout=12):
        # The CLI may emit a diagnostic containing a raw path. Never forward
        # stderr or exception strings. Only known error codes cross the bridge.
        try:
            with tempfile.TemporaryFile() as output:
                process = subprocess.run(
                    self._argv + list(args), stdin=subprocess.DEVNULL, stdout=output,
                    stderr=subprocess.DEVNULL, timeout=timeout, check=False, env=self._child_env(args),
                )
                _require(output.tell() <= 8 * 1024 * 1024, "Too many results. Narrow the search.")
                output.seek(0)
                data = json.load(output)
        except subprocess.TimeoutExpired:
            raise RuntimeError("The engine timed out. Check the queue before retrying.") from None
        except (OSError, ValueError, RecursionError):
            raise RuntimeError("The engine did not return a valid response.") from None
        if isinstance(data, dict) and "error" in data and "state" not in data:
            raise RuntimeError(_ERRORS.get(data["error"], "The engine could not complete this request."))
        report = isinstance(data, dict) and "results" in data and "sources" in data
        _require(not process.returncode or (args[0] == "search" and report),
                 "The engine could not complete this request.")
        return data

    def _indexers(self):
        with self._lock:
            if self._providers is None:
                providers = []
                for item in self._call("indexers"):
                    if not item["adult"]:
                        providers.append({
                            "id": item["id"], "name": _visible(item["name"]), "adult": False,
                            "categories": [v for v in item["categories"] if v in _CATEGORIES],
                            "enabled_by_default": item["enabled_by_default"],
                            "can_page": item["can_page"],
                            "warning": _visible(item["warning"]) or None,
                        })
                for name in self._configured:
                    providers.append({"id": name, "name": name, "adult": False,
                                      "categories": sorted(_CATEGORIES - {"all"}),
                                      "can_page": True, "enabled_by_default": False, "warning": None})
                self._providers = providers
            return [dict(p, categories=list(p["categories"])) for p in self._providers]

    def _search_args(self, data):
        _require(isinstance(data, dict)
                 and data.keys() <= {"query", "indexers", "category", "sort", "page", "after"})
        query, indexers = data.get("query"), data.get("indexers", [])
        category, sort, page = data.get("category", "all"), data.get("sort", "best"), data.get("page", 1)
        _require(_valid_text(query, 1024) and len(query.encode()) <= 1024, "Enter a shorter search term.")
        _require(not resembles_link(query), "Enter a title to search. Add links and files separately.")
        _require(category in _CATEGORIES and sort in _SORTS and type(page) is int and 1 <= page <= 1_000_000)
        _require(isinstance(indexers, list) and len(indexers) <= 64)
        # An omitted list requests defaults. Unchecking every source must
        # never silently turn the public defaults back on.
        _require(indexers or "indexers" not in data, "Choose at least one indexer.")
        allowed = {p["id"] for p in self._indexers()}
        _require(all(isinstance(i, str) and i in allowed for i in indexers)
                 and len(indexers) == len(set(indexers)), "Choose a listed indexer.")
        args = ["search", "--category", category, "--sort", sort, "--page", str(page)]
        if "after" in data:
            cursor = data["after"]
            _require(type(cursor) is int and 0 <= cursor < 2**64)
            args.extend(["--after", str(cursor)])
        for provider in indexers:
            args.extend(["--indexer", provider])
        return args + ["--", query.strip()]

    def _report(self, data):
        secrets = [secret for row in data["sources"]
                   for secret in self._configured.get(row["id"], {}).values() if secret]

        def label(value):
            if any(secret in value for secret in secrets):
                return "[redacted]"
            return _visible(value)

        results = []
        for row in data["results"]:
            item = {k: row[k] for k in ("selection", "provider", "sources", "policy", "seeders",
                                         "leechers", "size_bytes", "published_at", "category",
                                         "direct", "available")}
            item["id"] = label(row["id"])
            item["name"] = label(row["name"])
            item["warning"] = _visible(row["warning"]) or None
            item["filename"] = _suggest(item["name"], item["provider"])
            results.append(item)
        sources = []
        for row in data["sources"]:
            status = {k: row[k] for k in ("id", "count", "elapsed_ms", "next_cursor")}
            status["error"] = _code(row.get("error"))
            sources.append(status)
        return {"results": results, "sources": sources}

    def _destination(self, name):
        path = self._downloads / _filename(name)
        _require(not self._downloads.is_symlink()
                 and self._downloads.resolve(strict=True) == self._downloads
                 and os.path.samestat(self._identity, self._downloads.stat()),
                 "The download directory changed. Restart the interface.")
        _require(not os.path.lexists(path), "That name is already in use. Choose a new one.")
        return str(path)

    def _status(self):
        if self._external:
            return "external"
        worker = self._worker
        if worker is not None and worker.poll() is None:
            return "running"
        return "idle"

    def _start(self):
        if self._status() != "idle":
            return
        options = ({"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if os.name == "nt"
                   else {"start_new_session": True})
        self._worker = subprocess.Popen(
            self._argv + ["run", "--watch"], stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=self._environment, **options,
        )
        try:
            self._worker.wait(timeout=0.12)
        except subprocess.TimeoutExpired:
            return
        raise RuntimeError("The worker could not start. Check whether another worker owns the queue.")

    def _stop(self):
        worker = self._worker
        if worker is None or worker.poll() is not None:
            return
        try:
            worker.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGTERM)
            worker.wait(timeout=15)
        except (OSError, subprocess.TimeoutExpired):
            if worker.poll() is None:
                worker.kill()
            worker.wait()
        self._worker = None

    def close(self):
        with self._lock:
            self._closed = True
            self._stop()

    def add_file(self, data: dict):
        """Only handle local paths after explicit terminal confirmation."""
        _require(self._slots.acquire(blocking=False), "The engine is busy. Try again shortly.")
        try:
            _require(isinstance(data, dict)
                     and data.keys() <= {"source", "filename", "confirmed", "private"})
            _require(data.get("confirmed") is True, "Confirm the local torrent before adding it.")
            private = data.get("private", False)
            _require(type(private) is bool)
            path = torrent_path(data.get("source"))
            message = "Choose a regular local .torrent file of at most 10 MiB."
            _require(path is not None, message)
            with self._lock:
                _require(not self._closed, "The interface has closed.")
                metadata = path.lstat()
                _require(stat.S_ISREG(metadata.st_mode) and 0 < metadata.st_size <= 10 * 1024 * 1024,
                         message)
                source = path.resolve(strict=True)
                _require(torrent_path(str(source)) and os.path.samestat(metadata, source.stat()), message)
                output = self._destination(data.get("filename"))
                args = ["add", str(source), "--output", output, "--enqueue"]
                if private:
                    args.append("--private")
                return self._queued(self._call(*args))
        except (OSError, TypeError, ValueError, KeyError, AttributeError, OverflowError):
            raise RuntimeError("Check that the local torrent file exists and is readable.") from None
        finally:
            self._slots.release()

    def request(self, action: str, data: dict):
        _require(self._slots.acquire(blocking=False), "The engine is busy. Try again shortly.")
        try:
            _require(isinstance(data, dict) and isinstance(action, str))
            _require(not self._closed, "The interface has closed.")
            if action == "info":
                _require(not data)
                return {"indexers": self._indexers(), "downloads": str(self._downloads),
                        "external": self._external}
            if action == "search":
                return self._report(self._call(*self._search_args(data), timeout=22))
            if action == "queue":
                _require(not data)
                jobs = [_job(j) for j in self._call("list")]
                config = self._call("config")
                fields = ("parallelism", "download_bps", "upload_bps", "offline")
                return {"jobs": jobs, "worker": self._status(),
                        "config": {k: config[k] for k in fields}}
            with self._lock:
                _require(not self._closed, "The interface has closed.")
                return self._change(action, data)
        except (OSError, TypeError, ValueError, KeyError, AttributeError, OverflowError):
            raise RuntimeError("Invalid request or unexpected engine response.") from None
        finally:
            self._slots.release()

    def _change(self, action, data):
        if action == "start":
            _require(not data)
            self._start()
            return {"worker": self._status()}
        if action == "add":
            _require(data.keys() <= {"source", "filename", "private"})
            command = _source(data["source"])
            private = data.get("private", False)
            _require(type(private) is bool and (not private or command == "add"))
            args = [command, data["source"], "--output", self._destination(data["filename"]), "--enqueue"]
            if private:
                args.append("--private")
            job = self._call(*args)
        elif action == "select":
            _require(data.keys() == {"search", "selection", "filename"})
            token = data["selection"]
            _require(isinstance(token, str) and re.fullmatch("[0-9a-f]{32}", token))
            output = self._destination(data["filename"])
            args = self._search_args(data["search"])
            job = self._call("search", "--select", token, "--enqueue", "--output", output,
                             *args[1:], timeout=30)
            _require("results" not in job, "The selected sources are unavailable.")
        else:
            _require(action in {"pause", "resume", "cancel", "remove", "verify"})
            _require(data.keys() == {"id"} and type(data["id"]) is int and 0 < data["id"] < 2**63)
            key = str(data["id"])
            if action == "verify":
                # Verification needs exclusive ownership. Never interrupt an
                # active transfer or signal a worker launched by another client.
                running = self._status() == "running"
                if running:
                    _require(not any(r["active"] or r["state"] == "queued" for r in self._call("list")),
                             "Wait for active transfers to finish before verifying.")
                    self._stop()
                try:
                    return self._call("verify", key, timeout=600)
                finally:
                    if running:
                        self._start()
            if action == "remove":
                return self._call("remove", key)
            if action != "resume":
                return _job(self._call(action, key))
            job = self._call("resume", key, "--enqueue")
        return self._queued(job)

    def _queued(self, job):
        result = _job(job)
        try:
            self._start()
        except (OSError, RuntimeError, subprocess.SubprocessError):
            # The transaction has committed. A worker conflict must never
            # turn this into a retryable selection, especially in a batch.
            result["warning"] = "Queued. Local worker did not start. Check Transfers."
        return result
