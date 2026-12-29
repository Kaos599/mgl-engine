"""Run with python3 -m unittest discover -s ui. No live indexers or swarms."""
import os
import tempfile
import threading
import time
import unittest
from pathlib import Path

try:
    import terminal as tui
except ImportError as error:
    raise unittest.SkipTest("curses unavailable") from error

HASH = "12ab" * 10
HIT = dict(name="Test image", filename="Test image", provider="example", available=True,
           selection="af" * 16, size_bytes=123456789, seeders=9, leechers=0)
JOB = dict(id=5, output="Test image", downloaded=512, total=1024, protocol="torrent",
           active=False, state="queued")


class FakeEngine:
    def __init__(self):
        self.calls = []
        self.block = threading.Event()
        self.block.set()
        self.results = [HIT]
        self.failed = set()

    def add_file(self, data):
        self.calls.append(("add_file", data))
        return JOB

    def request(self, action, data):
        self.calls.append((action, data))
        if action == "info":
            return dict(downloads="/downloads", external=True, indexers=[
                dict(id="example", name="Example", enabled_by_default=True),
                dict(id="other", name="Other", enabled_by_default=False),
            ])
        if action == "queue":
            return dict(jobs=[JOB], worker="external")
        if action == "search":
            self.block.wait(timeout=2)
            return dict(results=self.results, sources=[dict(id="example", count=len(self.results))])
        if action == "select":
            self.block.wait(timeout=2)
            if data["selection"] in self.failed:
                raise RuntimeError("Source unavailable.")
        if action == "verify":
            raise RuntimeError("Verification failed.")
        return JOB


class Window:
    def __init__(self, rows, columns):
        self.rows, self.columns = rows, columns

    def erase(self):
        self.written = []

    def addstr(self, y, x, text, attrs):
        assert text == tui.clean(text)
        assert 0 <= y < self.rows and 0 <= x < self.columns
        assert x + sum(map(tui.width, text)) < self.columns
        self.written.append(text)

    def getmaxyx(self):
        return self.rows, self.columns

    def refresh(self):
        pass


def wait(app):
    deadline = time.monotonic() + 5
    while app.pending and time.monotonic() < deadline:
        app.tick()
        time.sleep(0.005)
    if app.pending:
        raise AssertionError(app.pending)


class TerminalTests(unittest.TestCase):
    def setUp(self):
        self.engine = FakeEngine()
        self.app = tui.Terminal(self.engine)
        self.app.request("info")
        wait(self.app)
        self.app.key(tui.ESC)  # Command mode for shortcut tests.

    def keys(self, *keys):
        for k in keys:
            self.app.key(k)

    def test_initial_search_suggestions_do_not_contact_indexers_until_selected(self):
        self.app = tui.Terminal(self.engine)
        self.app.request("info")
        wait(self.app)
        self.assertEqual(self.app.mode, "query")
        self.keys("?")
        self.assertEqual(self.app.mode, "help")
        self.keys(tui.ESC, "\n", "j")
        self.assertEqual(self.app.mode, "suggestions")
        self.assertFalse(any(k == "search" for k, _ in self.engine.calls))
        self.keys(tui.ESC, "\t")
        self.assertEqual(self.app.tab, 1)
        self.keys("/", "\n", "j", "\n")
        wait(self.app)
        self.assertEqual(self.app.searched["query"], tui.SUGGESTIONS[1])
        self.assertEqual(self.app.searched["indexers"], ["example"])

    def test_dragged_torrent_needs_confirmation_and_never_becomes_search(self):
        for path in ['"/tmp/Test image.torrent"', "'Test image.TORRENT'"]:
            self.app = tui.Terminal(self.engine)
            self.app.paste(path)
            self.keys("\n")
            self.assertEqual(self.app.mode, "filename")
            self.assertEqual(self.app.editor.text, "Test image")
            self.keys(tui.ESC)
        self.assertFalse(any(k in ("search", "add", "add_file") for k, _ in self.engine.calls))
        self.app.paste(path)
        self.keys("\n", "\x10", "\n")
        wait(self.app)
        self.assertIn(("add_file", dict(source=path, filename="Test image", private=True,
                                        confirmed=True)), self.engine.calls)

    def marks(self):
        self.engine.results = [
            dict(HIT, selection=f"{i:032x}", direct=True, filename="Example.epub") for i in (1, 2, 3)
        ]
        self.keys("/", *"example", "\n")
        wait(self.app)
        self.keys(" ", "j", " ", "j", " ", "d")
        self.assertEqual(self.app.mode, "batch")
        self.assertEqual(len(self.app.batch), 3)
        self.assertFalse(any(k == "select" for k, _ in self.engine.calls))
        for height, cols in ((16, 46), (24, 80)):
            screen = tui.Screen(Window(height, cols), {})
            screen.draw(self.app)
            self.assertIn("Example (2).epub", screen.win.written)

    def test_batch_preserves_individual_tokens_and_names_and_failed_marks(self):
        self.marks()
        self.engine.failed = {self.engine.results[1]["selection"]}
        self.keys("\n", "\n", "d")
        wait(self.app)
        selected = [d for k, d in self.engine.calls if k == "select"]
        self.assertEqual([d["selection"] for d in selected], [r["selection"] for r in self.engine.results])
        self.assertTrue(all(d["search"] == self.app.searched for d in selected))
        self.assertEqual([d["filename"] for d in selected], [
            "Example.epub", "Example (2).epub", "Example (3).epub"])
        self.assertEqual(self.app.mode, "report")
        self.assertEqual(self.app.marked, self.engine.failed)
        self.assertEqual(len(self.app.added), 2)
        self.engine.failed.clear()
        self.keys(tui.ESC, "d", "y")
        wait(self.app)
        self.assertEqual(self.app.tab, 1)
        self.assertFalse(self.app.marked)
        self.assertEqual(len(self.app.added), 3)
        self.assertEqual(self.app.added[self.engine.results[1]["selection"]], "Example (2).epub")
        self.keys(tui.ESC, "d", "\n")
        self.assertEqual(len([k for k, _ in self.engine.calls if k == "select"]), 4)

    def test_worker_start_failure_does_not_retry_committed_jobs(self):
        from unittest.mock import patch
        self.marks()
        original = self.engine.request

        def reply(action, data):
            if action == "select":
                return {**JOB, "warning": "Queued."}
            return original(action, data)

        with patch.object(self.engine, "request", side_effect=reply):
            self.keys("\n")
            wait(self.app)
        self.assertEqual(self.app.tab, 1)
        self.assertFalse(self.app.marked)
        self.assertEqual(len(self.app.added), 3)
        self.assertEqual(self.app.notice, "Queued.")

    def test_batch_cancellation_stops_after_current_and_never_duplicates(self):
        self.marks()
        self.engine.block.clear()
        self.addCleanup(self.engine.block.set)
        self.keys("\n", "\n", "d", "\n", tui.ESC)
        self.assertEqual(self.app.mode, "adding")
        self.engine.block.set()
        wait(self.app)
        self.assertEqual(self.app.mode, "report")
        self.assertEqual(len(self.app.marked), 2)
        self.assertEqual(len([k for k, _ in self.engine.calls if k == "select"]), 1)

    def test_new_search_or_changed_indexers_clear_marks(self):
        self.marks()
        self.keys(tui.ESC, "]")
        wait(self.app)
        self.assertFalse(self.app.marked)
        self.keys(" ", "i", " ", tui.ESC, "d")
        self.assertFalse(self.app.marked)
        self.assertFalse(self.app.results)
        self.assertFalse(any(k == "select" for k, _ in self.engine.calls))

    def test_d_without_marks_edits_the_current_name(self):
        self.keys("/", "x", "\n")
        wait(self.app)
        self.keys("d")
        self.assertEqual(self.app.mode, "filename")
        self.assertEqual(self.app.editor.text, HIT["filename"])

    def test_search_keeps_request_and_selection_bound_to_one_result(self):
        self.keys("i", "j", " ", "\n", *"image", "\n")
        wait(self.app)
        self.keys("s", "j", "\n")
        wait(self.app)
        self.keys("c", "j", "\n")
        wait(self.app)
        self.keys("]")
        wait(self.app)
        params = dict(query="image", page=2, indexers=["example", "other"],
                      category="movies", sort="seeders")
        self.assertEqual(self.app.searched, params)
        self.keys("\n", "\x15", *"Example")
        self.assertFalse(any(k == "select" for k, _ in self.engine.calls))
        self.keys("\n")
        wait(self.app)
        self.assertIn(("select", dict(search=params, selection=HIT["selection"], filename="Example")),
                      self.engine.calls)
        self.assertEqual(self.app.tab, 1)

    def test_pasted_input_is_never_executed_or_sent_as_a_search(self):
        self.app.paste("bad\nq\n")
        self.assertFalse(self.app.quitting)
        self.assertFalse(self.app.mode)
        self.keys("/")
        self.app.paste("https://example.invalid/f%20x.iso?key=secret")
        self.keys("\n")
        self.assertEqual(self.app.editor.text, "f x.iso")
        self.keys(tui.ESC)
        self.app.paste(f"magnet:?xt=urn:btih:{HASH}&dn=Archive")
        self.keys("\n", "\x10", "\n")
        wait(self.app)
        data = [d for action, d in self.engine.calls if action == "add"]
        self.assertEqual(len(data), 1)
        self.assertEqual(data[0]["filename"], "Archive")
        self.assertTrue(data[0]["private"])
        self.assertFalse(any(k == "search" for k, _ in self.engine.calls))

    def test_indexer_changes_invalidate_cached_and_inflight_results(self):
        self.keys("/", "x", "\n")
        wait(self.app)
        self.assertEqual(len(self.app.results), 1)
        self.keys("i", " ", tui.ESC, "\n")
        self.assertFalse(self.app.results)
        self.assertEqual(self.app.mode, "query")
        self.keys("\n")  # Empty explicitly selected list cannot trigger defaults.
        self.assertEqual(self.app.tab, 2)
        self.assertEqual(sum(a == "search" for a, _ in self.engine.calls), 1)
        self.engine.block.clear()
        self.addCleanup(self.engine.block.set)
        self.keys(" ", "\n", "i", " ")
        self.engine.block.set()
        wait(self.app)
        self.assertFalse(self.app.results)
        self.assertFalse(self.app.searched)
        self.assertFalse(any(a == "select" for a, _ in self.engine.calls))

    def test_no_implicit_defaults_or_embedded_urls(self):
        for query in ["https:/test.invalid", "bad magnet:?xt=thing", "https://[", "www.example.org",
                      "ftp://example.org", "http//example.org/path?key=secret"]:
            self.keys("/", *query, "\n", tui.ESC)
        self.app.info = {}
        self.keys("/", "x", "\n")
        wait(self.app)
        self.assertFalse(any(a == "search" for a, _ in self.engine.calls))

    def test_cursor_is_scoped_to_page_and_original_selection(self):
        self.app.info["indexers"][0]["id"] = "torrentscsv"
        self.app.defaults()
        self.app.query = "sample"
        self.app.cursors = {2: 98, 3: 42}
        self.app.search(2)
        wait(self.app)
        self.assertEqual(self.app.searched["after"], 98)
        self.keys("\n", "\n")
        wait(self.app)
        selected = next(data for action, data in self.engine.calls if action == "select")
        self.assertEqual(selected["search"]["after"], 98)
        self.app.search()
        wait(self.app)
        self.assertNotIn("after", self.app.searched)

    def test_active_order_and_transfer_estimate(self):
        from unittest.mock import patch
        job = dict(JOB, state="running", active=True, downloaded=100, total=3600)
        done = dict(JOB, id=10, state="complete", active=False)
        with patch.object(tui.time, "monotonic", side_effect=[2, 4, 5]):
            self.app.update_jobs(dict(worker="running", jobs=[done, job]))
            job = dict(job, downloaded=200)
            self.app.update_jobs(dict(worker="running", jobs=[done, job]))
            self.assertEqual(self.app.jobs[0]["id"], job["id"])
            self.assertEqual(tui.timing(job, self.app.speeds[job["id"]]), "50 B/s  ·  1m 8s left")
            self.app.update_jobs(dict(worker="running", jobs=[done]))
            self.assertEqual(self.app.speeds, {})

    def test_selection_survives_refresh_and_destructive_commands_pin_identity(self):
        self.keys("t", "x")
        self.app.update_jobs(dict(worker="idle", jobs=[dict(JOB, id=10), JOB]))
        self.assertEqual(self.app.positions[1], 1)
        self.app.update_jobs(dict(worker="idle", jobs=[dict(JOB, id=10)]))
        self.keys("y")
        wait(self.app)
        self.assertIn(("cancel", {"id": 5}), self.engine.calls)
        self.keys("d", "\n")
        self.assertFalse(any(k == "remove" for k, _ in self.engine.calls))

    def test_background_search_does_not_block_queue_and_errors_are_visible(self):
        self.engine.block.clear()
        self.addCleanup(self.engine.block.set)
        self.keys("/", "a", "\n", "t")
        self.assertIn("search", self.app.pending)
        self.assertEqual(self.app.tab, 1)
        self.engine.block.set()
        wait(self.app)
        self.app.jobs = [dict(JOB, state="complete")]
        self.keys("v")
        wait(self.app)
        self.assertTrue(self.app.error)
        self.assertEqual(self.app.notice, "Verification failed.")

    def test_editing_and_untrusted_text_fit_small_and_wide_screens(self):
        editor = tui.Editor("abcd")
        for key in (tui.curses.KEY_LEFT, tui.curses.KEY_BACKSPACE, "!", tui.curses.KEY_HOME, "X"):
            editor.key(key)
        self.assertEqual(editor.text, "Xab!d")
        malicious = "a\x1b]0;title\x07\n\u202e" + "月" * 100
        self.app.results = [dict(HIT, name=malicious)]
        self.app.jobs = [dict(JOB, output=malicious, total=None)]
        self.app.notice = malicious
        for height, cols in ((9, 30), (16, 46), (24, 80), (50, 144)):
            screen = tui.Screen(Window(height, cols), {})
            for tab in range(3):
                self.app.tab = tab
                for mode in ("", "help", "category", "sort", "query"):
                    self.app.mode = mode
                    self.app.editor = tui.Editor(malicious)
                    self.assertEqual(screen.draw(self.app), cols >= 46)

    @unittest.skipUnless(os.environ.get("MGL_BIN"), "Set MGL_BIN to run a real offline queue")
    def test_real_queue_with_worker_disabled(self):
        from engine import Engine
        with tempfile.TemporaryDirectory() as root:
            app_engine = Engine(os.environ["MGL_BIN"], Path(root) / "state", Path(root) / "out",
                                external=True)
            try:
                self.app = tui.Terminal(app_engine)
                self.app.request("info")
                wait(self.app)
                self.assertTrue(self.app.enabled)
                self.keys(*HASH, "\n", "\n")
                wait(self.app)
                self.assertEqual(self.app.worker, "external")
                self.assertEqual(self.app.jobs[0]["state"], "queued")
                self.keys("a", *HASH, "\n", "\n")
                wait(self.app)
                self.assertTrue(self.app.error)
                self.assertEqual(self.app.mode, "filename")
                self.assertEqual(self.app.editor.text, HASH)
                self.keys(tui.ESC)
                for keys, state in [("p", "paused"), ("r", "queued"), ("xy", "cancelled")]:
                    self.keys(*keys)
                    wait(self.app)
                    self.assertEqual(self.app.jobs[0]["state"], state)
                self.keys("d", "y")
                wait(self.app)
                self.assertFalse(self.app.jobs)
            finally:
                app_engine.close()
