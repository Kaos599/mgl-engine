"""Run with MGL_BIN=/path/to/mgl python3 -m unittest discover -s ui."""

from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

from engine import Engine, resembles_link, torrent_path, _filename, _source, _suggest, _visible

BIN = os.environ.get("MGL_BIN")
HASH = "1234567890abcdeffedcba098765432112345678"
BODY = bytes(range(251)) * 1201


class Origin(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = urlsplit(self.path)
        if path.path == "/api":
            query = parse_qs(path.query)
            self.server.calls.append(query)
            if query.get("q") == ["fail"]:
                return self.send_error(503)
            response = f"""<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>
                <item><title>Sample hidden https://cdn.example.org?key=hidden</title>
                  <torznab:attr name="infohash" value="{HASH}" />
                  <torznab:attr name="seeders" value="7" />
                </item></channel></rss>""".encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/rss+xml")
        elif path.path == "/payload":
            if path.query == "wait":
                self.server.started.set()
                self.server.release.wait(timeout=15)
                return
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
            response = BODY
            if match:
                lo = int(match[1])
                hi = int(match[2]) if match[2] else len(BODY) - 1
                response = BODY[lo:hi + 1]
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {lo}-{hi}/{len(BODY)}")
            else:
                self.send_response(200)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("ETag", '"local-fixture"')
        else:
            return self.send_error(404)
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)


class Validation(unittest.TestCase):
    def test_drafts(self):
        for text in ["ubuntu.iso", "lecture.epub", "movie.mkv"]:
            self.assertFalse(resembles_link(text))
        for text in ["http%3A%2F%2Fexample.org", "bad magnet:?xt=abc", "example.org/x?key=t"]:
            self.assertTrue(resembles_link(text))

    def test_path_recognition_is_separate_from_search_and_url_import(self):
        for value in ['"My ISO.torrent"', "'My ISO.torrent'", "My ISO.torrent"]:
            self.assertEqual(torrent_path(value), Path("My ISO.torrent"))
        if os.name == "posix":
            self.assertEqual(torrent_path(r"My\ ISO.torrent"), Path("My ISO.torrent"))
        for value in ["file:///tmp/iso.torrent", "https://example.org/iso.torrent",
                      r"\\server\file.torrent", "//server/file.torrent", "not-a-torrent",
                      "magnet:?xt=urn:btih:abc.torrent", "file.torrent.bak", "bad\0name.torrent"]:
            self.assertIsNone(torrent_path(value))
        for value in ["example.torrent", "draft.TORRENT", "'My ISO.torrent'", '"a b.torrent"',
                      r"C:\Users\Some User\file.bin", "C:/Documents/file", r"\\server\file",
                      "/home/user/example.bin", "'/Users/name/example'", "draft ./docs/report",
                      "~/Downloads/a", "../folder/item", "~/", "/", "dir/", "../",
                      "%2Fhome%2Fme", "file%252Etorrent"]:
            self.assertTrue(resembles_link(value), value)

    def test_names(self):
        for name in [None, "", ".", "..", ".mgl", "/tmp/file", "../file", "a/b",
                     "a\\b", "C:drive", "CON.txt", "NUL", "com2.pdf", "ab\x00c",
                     "odd ", "file.", "name\u202e", "x" * 201, "é" * 150]:
            with self.subTest(name=name), self.assertRaises(RuntimeError):
                _filename(name)
        self.assertEqual(_filename("日本語 2.pdf"), "日本語 2.pdf")
        self.assertEqual(_suggest("../Draft:1", "gutenberg"), "_Draft_1.epub")
        self.assertEqual(_suggest("CON", "librivox"), "download.zip")
        self.assertLessEqual(len(_suggest("歌" * 300, "librivox").encode()), 200)

    def test_only_urls_and_torrent_ids(self):
        for value in [None, "", "file.torrent", "file:///tmp/input", "/tmp/input.torrent",
                      "--help", "magnet:?dn=name", "0" * 40, "https:///a", "http://[", "ftp://host",
                      "http://user:pass@example.org", "https://example.org:70000", "https://host/\n",
                      f"magnet:?xt=urn:btih:{HASH}&xt=urn:btih:{'b' * 40}"]:
            with self.assertRaises(RuntimeError):
                _source(value)
        self.assertEqual(_source("https://example.org/name?q=a&v=b"), "download")
        self.assertEqual(_source(HASH), "add")
        self.assertEqual(_source(f"magnet:?xt=urn:btih:{HASH}&dn=Sample"), "add")
        self.assertEqual(_visible("Name\u202e http://example.org?a=b\x01"), "Name [link]")


@unittest.skipUnless(BIN, "Set MGL_BIN to the native mgl CLI")
class Integration(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Origin)
        self.server.calls = []
        self.server.started = threading.Event()
        self.server.release = threading.Event()
        self.addCleanup(self.server.release.set)
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        threading.Thread(target=self.server.serve_forever, args=(0.05,), daemon=True).start()
        self.url = "http://127.0.0.1:" + str(self.server.server_port)
        env = patch.dict(os.environ, {"MGL_TORZNAB_FIXTURE_URL": self.url,
                                      "MGL_TORZNAB_FIXTURE_KEY": "hidden"})
        env.start()
        self.addCleanup(env.stop)
        self.downloads = self.root / "downloads"

    def engine(self, external=False):
        engine = Engine(BIN, self.root / "queue", self.downloads, external)
        self.addCleanup(engine.close)
        return engine

    def test_local_download_lazy_worker_verify_and_close(self):
        engine = self.engine()
        self.assertEqual(engine.request("queue", {})["worker"], "idle")
        job = engine.request("add", {"source": self.url + "/payload?token=hidden",
                                     "filename": "my file.bin"})
        self.assertEqual(job["output"], "my file.bin")
        self.assertEqual(job["protocol"], "http")
        worker = engine._worker
        self.assertEqual(engine.request("start", {}), {"worker": "running"})
        self.assertIs(worker, engine._worker)
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            queue = engine.request("queue", {})
            if queue["jobs"][0]["state"] in {"complete", "failed"}:
                break
            time.sleep(.1)
        self.assertNotIn("hidden", json.dumps(queue))
        self.assertEqual(queue["jobs"][0]["state"], "complete")
        path = self.downloads / job["output"]
        self.assertEqual(path.read_bytes(), BODY)
        key = {"id": job["id"]}
        self.assertEqual(engine.request("verify", key), {"verified": job["id"]})
        self.assertIsNotNone(worker.poll())
        path.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "verification"):
            engine.request("verify", key)
        self.assertEqual(engine.request("queue", {})["worker"], "running")
        self.assertEqual(engine.request("remove", key), {"removed": job["id"]})
        self.assertTrue(path.exists())
        worker = engine._worker
        engine.close()
        self.assertIsNotNone(worker.poll())
        with self.assertRaises(RuntimeError):
            engine.request("start", {})

    @unittest.skipUnless(os.name == "posix", "CLI handles graceful SIGTERM on Unix")
    def test_watch_worker_close_recovers_an_active_job(self):
        engine = self.engine()
        job = engine.request("add", {"source": self.url + "/payload?wait", "filename": "pause.bin"})
        self.assertTrue(self.server.started.wait(timeout=8))
        worker = engine._worker
        engine.close()
        self.assertEqual(worker.returncode, 130)
        other = self.engine()
        saved, = other.request("queue", {})["jobs"]
        self.assertEqual(saved["state"], "queued")
        self.assertFalse(saved["active"])
        key = {"id": job["id"]}
        other.request("pause", key)
        other.request("resume", key)
        self.assertEqual(other.request("queue", {})["worker"], "running")
        other.request("cancel", key)
        self.server.release.set()

    def test_local_file_needs_terminal_confirmation_and_valid_metadata_path(self):
        engine = self.engine(external=True)
        sample = self.root / "image with spaces.torrent"
        sample.write_bytes(b"d4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:12345678901234567890ee")
        args = {"source": f"'{sample}'", "filename": "local", "private": True}
        with self.assertRaises(RuntimeError):
            engine.add_file(args)
        args["confirmed"] = True
        folder = self.root / "folder.torrent"
        folder.mkdir()
        empty = self.root / "empty.torrent"
        empty.touch()
        oversized = self.root / "large.torrent"
        with oversized.open("wb") as file:
            file.truncate(10 * 1024 * 1024 + 1)
        bad_sources = [folder, empty, oversized, self.root / "missing.torrent",
                       "file:///tmp/input.torrent", "http://example.org/input.torrent"]
        if os.name == "posix":
            symlink = self.root / "link.torrent"
            symlink.symlink_to(sample)
            bad_sources.append(symlink)
            pipe = self.root / "pipe.torrent"
            os.mkfifo(pipe)
            bad_sources.append(pipe)
        for source in bad_sources:
            with self.assertRaises(RuntimeError):
                engine.add_file(dict(args, source=str(source)))
        for bad in [{"confirmed": 1}, {"private": "yes"}, {"filename": "../elsewhere"}]:
            with self.assertRaises(RuntimeError):
                engine.add_file(dict(args, **bad))
        with patch.object(engine, "_call", wraps=engine._call) as command:
            job = engine.add_file(args)
            self.assertEqual(command.call_args.args[:2], ("add", str(sample.resolve())))
            self.assertIn("--private", command.call_args.args)
            self.assertIn("--enqueue", command.call_args.args)
        self.assertEqual((job["protocol"], job["output"], job["state"]), ("torrent", "local", "queued"))
        self.assertNotIn(str(sample), json.dumps(engine.request("queue", {})))

    def test_request_rejects_local_files_and_paths_before_searching(self):
        engine = self.engine(external=True)
        source = self.root / "local file.torrent"
        source.write_bytes(b"local")
        add = {"source": str(source), "filename": "payload"}
        cases = [("add_file", dict(add, confirmed=True)), ("add", add)]
        for value in [str(source), f"'{source}'", "example.torrent", r"C:\users\someone\private.txt"]:
            query = {"query": value, "indexers": ["torznab:fixture"]}
            cases.append(("search", query))
            cases.append(("select", {"search": query, "selection": "a" * 32, "filename": "target"}))
        for action, data in cases:
            with self.subTest(action=action), self.assertRaises(RuntimeError) as caught:
                engine.request(action, data)
            self.assertNotIn(source.name, str(caught.exception))
        self.assertEqual(self.server.calls, [])
        self.assertEqual(engine.request("queue", {})["jobs"], [])

    def test_external_worker_mode_and_controls(self):
        engine = self.engine(external=True)
        self.assertEqual(engine.request("start", {}), {"worker": "external"})
        job = engine.request("add", {"source": f"magnet:?xt=urn:btih:{HASH}",
                                     "filename": "my-folder", "private": True})
        self.assertEqual(job["protocol"], "torrent")
        key = {"id": job["id"]}
        for action, state in [("pause", "paused"), ("resume", "queued"), ("cancel", "cancelled")]:
            self.assertEqual(engine.request(action, key)["state"], state)
        engine.request("remove", key)
        self.assertEqual(engine.request("queue", {})["jobs"], [])
        self.assertIsNone(engine._worker)

    def test_torznab_search_exact_selection_and_redaction(self):
        # Keep the torrent queued. No discovery or external network is used.
        engine = self.engine(external=True)
        query = {"query": "--help", "indexers": ["torznab:fixture"], "sort": "seeders"}
        info = engine.request("info", {})
        self.assertFalse(any("mirrors" in row for row in info["indexers"]))
        self.assertIn("torznab:fixture", [row["id"] for row in info["indexers"]])
        report = engine.request("search", query)
        self.assertEqual(self.server.calls[0]["q"], ["--help"])
        self.assertEqual(self.server.calls[0]["apikey"], ["hidden"])
        self.assertNotIn("hidden", json.dumps([info, report]))
        self.assertNotIn(self.url, json.dumps([info, report]))
        row, = report["results"]
        self.assertEqual(row["id"], HASH)
        self.assertEqual(row["seeders"], 7)
        args = {"search": query, "selection": row["selection"], "filename": row["filename"]}
        with self.assertRaises(RuntimeError):
            engine.request("select", dict(args, selection="0" * 32))
        job = engine.request("select", args)
        self.assertEqual(job["protocol"], "torrent")
        self.assertEqual(job["state"], "queued")
        report = engine.request("search", dict(query, query="fail"))
        self.assertEqual(report["results"], [])
        self.assertTrue(report["sources"][0]["error"])

    def test_rejects_unknown_commands_paths_and_provider_overrides(self):
        engine = self.engine(external=True)
        args = {"source": self.url + "/payload", "filename": "item"}
        (self.downloads / "item").mkdir()
        for action, data in [
            ("config", {}), ("add", args), ("add", dict(args, filename="../escape")),
            ("add", dict(args, private="true")), ("add", dict(args, source="local.torrent")),
            ("pause", {"id": True}), ("cancel", {"id": 1, "force": True}),
            ("search", {"query": "test", "indexers": []}),
            ("search", {"query": "test", "after": True}),
            ("search", {"query": "test", "after": 2**64}),
            ("search", {"query": "test", "indexers": ["knaben=https://example.org"]}),
            ("search", {"query": "test", "indexers": ["yts,knaben"]}),
            ("search", {"query": "test", "indexers": ["torznab:unknown"]}),
            ("search", {"query": "test", "page": True}),
            ("search", {"query": "test", "category": "adult"}),
        ]:
            with self.subTest(action=action), self.assertRaises(RuntimeError):
                engine.request(action, data)
        self.assertFalse((self.root / "escape").exists())
        self.assertEqual(engine.request("queue", {})["jobs"], [])

    @unittest.skipIf(os.name == "nt", "Symlinks can require elevated privileges on Windows")
    def test_dangling_output_and_replaced_root(self):
        engine = self.engine(external=True)
        args = {"source": self.url + "/payload", "filename": "item"}
        (self.downloads / "item").symlink_to(self.root / "elsewhere")
        with self.assertRaises(RuntimeError):
            engine.request("add", args)
        self.downloads.rename(self.root / "original")
        self.downloads.symlink_to(self.root, target_is_directory=True)
        with self.assertRaises(RuntimeError):
            engine.request("add", args)

    def test_defaults_and_pagination_do_not_pass_other_secrets(self):
        engine = self.engine(external=True)
        args = engine._search_args({"query": "test"})
        self.assertNotIn("--indexer", args)
        self.assertNotIn("MGL_TORZNAB_FIXTURE_KEY", engine._child_env(args))
        self.assertNotIn("MGL_TORZNAB_FIXTURE_URL", engine._environment)
        args = engine._search_args({"query": "test", "indexers": ["torrentscsv"],
                                    "page": 2, "after": 2**64 - 1})
        self.assertEqual(args[args.index("--after") + 1], str(2**64 - 1))

    def test_failed_worker_reports_that_job_was_queued(self):
        engine = self.engine()
        with patch.object(engine, "_start", side_effect=OSError("hidden")):
            result = engine.request("add", {"source": self.url + "/payload", "filename": "one"})
        self.assertEqual(result["id"], 1)
        self.assertIn("Queued", result["warning"])
        self.assertNotIn("hidden", result["warning"])
        job, = engine.request("queue", {})["jobs"]
        self.assertEqual(job["state"], "queued")

    def test_bounded_parallel_requests(self):
        engine = self.engine(external=True)
        started = threading.Barrier(5)
        release = threading.Event()

        def call(action):
            if action == "list":
                started.wait(timeout=5)
                release.wait(timeout=5)
                return []
            return {"parallelism": 1, "offline": False, "download_bps": 0, "upload_bps": 0}

        with patch.object(engine, "_call", call), ThreadPoolExecutor(4) as pool:
            pending = [pool.submit(engine.request, "queue", {}) for _ in range(4)]
            try:
                started.wait(timeout=5)
                with self.assertRaisesRegex(RuntimeError, "busy"):
                    engine.request("queue", {})
            finally:
                release.set()
            self.assertTrue(all(job.result()["worker"] == "external" for job in pending))
