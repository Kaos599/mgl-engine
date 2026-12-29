"""Drive the standalone Maglev executable through a Unix PTY and a separate JSON client.

MGL_BIN=target/debug/maglev python3 scripts/terminal_test.py
Only the loopback HTTP fixture runs transfers. Torrent jobs stay in an external-worker queue.
"""

import codecs
import contextlib
import fcntl
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import subprocess
import tempfile
import termios
import threading
import time
import unicodedata
import unittest
from urllib.parse import parse_qs, urlsplit

BIN = Path(os.environ.get("MGL_BIN", "target/debug/maglev")).resolve()
BODY = bytes(range(251)) * 16000
KEY = "never-render-this-key"
ROWS, COLS = 34, 112


class Origin(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        endpoint = urlsplit(self.path)
        self.server.paths.append(endpoint.path)
        if endpoint.path == "/api":
            params = parse_qs(endpoint.query)
            if params.get("apikey") != [KEY] or params.get("q") != ["sample"]:
                return self.send_error(400)
            page = params.get("offset", ["0"])[0]
            letters = {"0": "ab", "50": "cd"}.get(page, "")
            items = "".join(f"""
                <item><title>Sample {letter}</title>
                <torznab:attr name="infohash" value="{letter * 40}"/>
                <torznab:attr name="seeders" value="5"/>
                </item>""" for letter in letters)
            xml = f'<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>{items}</channel></rss>'
            body = xml.encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/rss+xml")
        elif endpoint.path == "/payload.bin":
            start, end = 0, len(BODY) - 1
            request = self.headers.get("Range")
            if request:
                match = re.fullmatch(r"bytes=(\d+)-(\d*)", request)
                if not match:
                    return self.send_error(416)
                start = int(match[1])
                end = min(int(match[2] or end), end)
            body = BODY[start:end + 1]
            self.send_response(206 if request else 200)
            if request:
                self.send_header("Content-Range", f"bytes {start}-{end}/{len(BODY)}")
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("ETag", '"fixture-v1"')
            self.send_header("Accept-Ranges", "bytes")
        else:
            return self.send_error(404)
        self.send_header("Content-Length", str(len(body)))
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            self.end_headers()
            if len(body) > 65536:
                self.wfile.write(body[:65536])
                self.server.started.set()
                self.server.release.wait(timeout=30)
                body = body[65536:]
            self.wfile.write(body)


class Screen:
    """Reconstruct Ratatui's incremental cell writes, including split UTF-8 and CSI sequences."""
    csi = re.compile(r"\x1b\[([0-?]*)([ -/]*)([@-~])")

    def __init__(self):
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.pending = ""
        self.cells = [[" "] * COLS for _ in range(ROWS)]
        self.row = self.column = 0

    def feed(self, chunk):
        text = self.pending + self.decoder.decode(chunk)
        self.pending = ""
        at = 0
        while at < len(text):
            char = text[at]
            if char == "\x1b":
                seq = self.csi.match(text, at)
                if not seq:
                    self.pending = text[at:]
                    break
                args, _, op = seq.groups()
                if op == "H":
                    self.row, self.column = (int(n) - 1 for n in (args or "1;1").split(";"))
                elif op == "J" and args == "2":
                    self.cells = [[" "] * COLS for _ in range(ROWS)]
                at = seq.end()
                continue
            at += 1
            if char.isprintable() and not unicodedata.combining(char):
                if self.row < ROWS and self.column < COLS:
                    self.cells[self.row][self.column] = char
                self.column += 2 if unicodedata.east_asian_width(char) in "WF" else 1

    def __str__(self):
        return "\n".join("".join(row).rstrip() for row in self.cells)


class Terminal(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="maglev terminal ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.downloads = self.root / "files"
        self.origin = ThreadingHTTPServer(("127.0.0.1", 0), Origin)
        self.origin.paths = []
        self.origin.started = threading.Event()
        self.origin.release = threading.Event()
        self.addCleanup(self.origin.server_close)
        self.addCleanup(self.origin.shutdown)
        self.addCleanup(self.origin.release.set)
        threading.Thread(target=self.origin.serve_forever, args=(0.05,), daemon=True).start()
        self.base = f"http://127.0.0.1:{self.origin.server_port}"
        self.env = {
            "TERM": "xterm-256color", "PATH": "", "HOME": temp.name,
            "MGL_STATE_DIR": str(self.root / "queue"), "NO_PROXY": "*",
            "MGL_TORZNAB_LOCAL_URL": self.base, "MGL_TORZNAB_LOCAL_KEY": KEY,
        }
        prefs = self.cli("preferences", "--indexer", "torznab:local")
        self.assertEqual(prefs["indexers"], ["torznab:local"])

    def cli(self, *args):
        result = subprocess.run([BIN, "--json", *args], cwd=self.root, env=self.env,
                                capture_output=True, timeout=15, check=True)
        self.assertNotIn(KEY.encode(), result.stdout + result.stderr)
        return json.loads(result.stdout)

    def launch(self, *args, rows=ROWS, cols=COLS):
        self.master, slave = pty.openpty()
        self.addCleanup(os.close, self.master)
        self.addCleanup(os.close, slave)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        before = termios.tcgetattr(slave)
        self.screen = Screen()
        self.output = bytearray()
        self.child = subprocess.Popen([BIN, *args], cwd=self.root, env=self.env,
                                      stdin=slave, stdout=slave, stderr=slave, start_new_session=True)

        def cleanup():
            if self.child.poll() is None:
                self.child.kill()
                self.child.wait(timeout=10)
            else:
                self.assertEqual(self.child.returncode, 0)
                self.assertEqual(before, termios.tcgetattr(slave))
                self.assertNotIn(KEY.encode(), self.output)

        self.addCleanup(cleanup)
        self.expect("Search or browse")

    def send(self, keys):
        os.write(self.master, keys.encode())

    def paste(self, value):
        self.send("\x1b[200~" + value + "\x1b[201~\r")

    def wait(self, description, condition):
        deadline = time.monotonic() + 20
        while True:
            stopped = self.child.poll() is not None
            if condition():
                return
            if time.monotonic() > deadline or stopped:
                self.fail(f"Waiting for {description}. Last frame:\n{self.screen}")
            # Keep draining the PTY while the application restores termios on Darwin.
            if select.select([self.master], [], [], 0.05)[0]:
                data = os.read(self.master, 65536)
                self.output.extend(data)
                self.screen.feed(data)

    def expect(self, label):
        self.wait(label, lambda: label in str(self.screen))

    def quit(self):
        self.send("q")
        self.wait("clean terminal exit", lambda: self.child.poll() is not None)

    def test_documented_command_inventory(self):
        matrix = (Path(__file__).resolve().parents[1] / "docs/validation.md").read_text(encoding="utf-8")
        rows = dict(re.findall(r"^\| `(\w+)` \| ([^|]*)\|", matrix, re.MULTILINE))
        contract = self.cli("describe")
        self.assertEqual(set(rows), {cmd["name"] for cmd in contract["commands"]})
        for cmd in contract["commands"]:
            name = cmd["name"]
            with self.subTest(command=name):
                row = rows[name]
                documented = set(re.findall(r"(?<!\w)--?[\w-]+", row))
                options = {flag for arg in cmd["arguments"] for flag in (arg["flag"], arg["short"])
                           if flag and flag not in ("--json", "--state-dir")}
                self.assertEqual(documented, options)
                for alias in cmd["aliases"]:
                    self.assertIn(f"`{alias}`", row)
                for arg in cmd["arguments"]:
                    if arg["position"] is not None:
                        self.assertIn(arg["name"].upper(), row)
                help_text = subprocess.check_output([BIN, "help", name], env=self.env,
                                                    cwd=self.root, timeout=15, text=True)
                self.assertIn(f"maglev {name}", help_text)
        providers = self.cli("indexers")
        complete = self.cli("indexers", "--adult")
        self.assertEqual(providers, [p for p in complete if not p["adult"]])
        self.assertEqual(len({p["id"] for p in complete}), len(complete))
        self.assertEqual(self.cli("preferences", "--reset")["indexers"],
                         [p["id"] for p in providers if p["enabled_by_default"]])
        self.assertEqual(self.origin.paths, [])

    def test_default_launch_settings_and_local_media(self):
        self.launch()
        self.send("\t,")
        self.expect("Parallel downloads")
        self.send("\r\x153\r")
        self.expect("Settings saved")
        self.assertEqual(self.cli("config")["parallelism"], 3)
        self.send("jjj ")
        self.wait("offline switch", lambda: self.cli("config")["offline"])
        self.send("j\r\x152\r")
        self.wait("segment setting", lambda: self.cli("preferences")["segments"] == 2)
        self.send("m")
        self.paste(self.base + "/index.m3u8")
        self.expect("HLS playlist")
        self.assertEqual(self.origin.paths, [])
        self.quit()

    def test_indexers_can_be_cleared_without_falling_back_to_public_search(self):
        self.launch("tui")
        self.send("\ti")
        self.expect("Only enabled indexers")
        self.send("\x1b[F")  # End, the single environment-provided Torznab endpoint
        self.expect("torznab:local")
        self.send(" ")
        self.expect("0 enabled")
        self.assertEqual(self.cli("preferences")["indexers"], [])
        self.send("\r")
        self.expect("Search or browse")
        self.paste("sample")
        self.expect("Select at least one source")
        self.assertEqual(self.origin.paths, [])
        self.quit()

    def test_resize_prompt_blocks_hidden_edits_but_allows_exit(self):
        self.launch("tui", "--external-worker", "--no-motion")
        self.send("\x1b[Z")
        self.expect("Parallel downloads")
        before = self.cli("config")
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", 12, 40, 0, 0))
        os.kill(self.child.pid, signal.SIGWINCH)
        self.expect("resize to")
        self.send("\r\x159\r")
        self.paste("sample")
        self.send("\x03")
        self.wait("Ctrl+C while small", lambda: self.child.poll() is not None)
        self.assertEqual(self.cli("config"), before)
        self.assertEqual(self.cli("list"), [])
        self.assertEqual(self.origin.paths, [])

    def test_resize_blocks_hidden_transfer_confirmation(self):
        self.launch("tui", "--external-worker", "--no-motion")
        self.paste(self.base + "/payload.bin")
        self.expect("Enter Queue")
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", 12, 40, 0, 0))
        os.kill(self.child.pid, signal.SIGWINCH)
        self.expect("resize to")
        self.send("\r\x03")
        self.wait("Ctrl+C exit", lambda: self.child.poll() is not None)
        self.assertEqual(self.cli("list"), [])
        self.assertEqual(self.origin.paths, [])

    def test_search_paging_resize_and_help(self):
        self.launch("tui", "--external-worker", "--no-motion")
        self.send("?")
        self.expect("Keyboard guide")
        for rows, cols, message in [(12, 40, "resize to"), (ROWS, COLS, "Keyboard guide")]:
            fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
            os.kill(self.child.pid, signal.SIGWINCH)
            self.expect(message)
        self.send("?")
        self.expect("Search or browse")
        self.paste("sample")
        self.expect("Sample a")
        self.send(" ]")
        self.expect("Sample c")
        self.expect("0 marked")
        self.send("]")
        self.expect("No matches")
        self.send("[")
        self.expect("Sample d")
        self.send("[")
        self.expect("Sample b")
        self.assertEqual(self.origin.paths, ["/api"] * 5)
        self.assertEqual(self.cli("list"), [])
        self.quit()

    def test_external_torrent_selection_and_controls(self):
        self.launch("tui", "--external-worker", "--downloads", self.downloads)
        self.paste("sample")
        self.expect("Sample a")
        self.expect("Sample b")
        self.send(" j d")
        self.expect("Review 2 downloads")
        self.assertEqual(self.cli("list"), [])
        self.send("\r")
        self.expect("2 added.")
        jobs = self.cli("list")
        self.assertEqual({Path(j["output"]).name for j in jobs}, {"Sample a", "Sample b"})
        self.assertTrue(all(j["state"] == "queued" and j["protocol"] == "torrent" for j in jobs))
        self.assertEqual(self.origin.paths, ["/api"])
        self.send("x")
        self.expect("Cancel transfer #")
        self.assertTrue(all(j["state"] == "queued" for j in self.cli("list")))
        self.send("y")
        self.expect("Cancelled")
        cancelled, = [j for j in self.cli("list") if j["state"] == "cancelled"]
        self.send("d")
        self.expect(f"Remove transfer #{cancelled['id']}?")
        self.send("y")
        self.expect(f"Remove · job #{cancelled['id']} succeeded")
        remaining, = self.cli("list")
        self.assertEqual(remaining["state"], "queued")
        source = self.root / "local example.torrent"
        source.write_bytes(b"d4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:12345678901234567890ee")
        self.send("a")
        self.paste(f"'{source}'")
        self.expect("Download folder")
        self.expect("local example")
        self.send("\x10")
        self.expect("Discovery private")
        self.send("\r")
        self.expect("1 added.")
        self.assertIn("local example", [Path(j["output"]).name for j in self.cli("list")])
        self.assertEqual(self.origin.paths, ["/api"])
        self.quit()

    def test_settings_and_media_across_processes(self):
        self.launch("ui", "--external-worker")
        self.send("\x1b[Z")
        self.expect("Parallel downloads")
        for index, (command, key, value) in enumerate([
            ("config", "parallelism", 3),
            ("config", "download_bps", 123457),
            ("config", "upload_bps", 100003),
            ("config", "offline", True),
            ("preferences", "segments", 7),
            ("preferences", "seed", True),
            ("preferences", "private", True),
            ("preferences", "limit", 12),
            ("preferences", "timeout", 13),
            ("preferences", "include_dead", True),
            ("preferences", "motion", False),
        ]):
            with self.subTest(key=key):
                self.send(("j" if index else "") + (" " if isinstance(value, bool) else f"\r\x15{value}\r"))
                self.wait(key, lambda: self.cli(command)[key] == value)
        self.send("j\r")
        self.expect("Only enabled indexers")
        self.send("d")
        self.expect("6 enabled")
        self.assertEqual(len(self.cli("preferences")["indexers"]), 6)
        self.send("m")
        self.paste(self.base + "/unknown")
        self.expect("No MIME type supplied")
        self.send("h")
        self.paste("application/dash+xml")
        self.expect("DASH playlist")
        self.send("d")
        self.expect("7 segments")
        self.expect("DASH playlist")
        self.send("\x13")
        self.paste("abc")
        self.expect("64-digit SHA-256")
        self.send("\x1b")
        self.expect("Download file")
        self.send("\x1b")
        self.expect("Enter URL")
        self.quit()
        self.assertEqual(self.origin.paths, [])
        self.assertFalse(self.cli("preferences")["motion"])
        self.assertEqual(self.cli("config")["download_bps"], 123457)
        self.assertEqual(self.cli("list"), [])

    def test_shortcuts_and_single_result(self):
        self.launch("tui", "--external-worker")
        self.send("\r")
        # Wait for the bottom of this frame. Its title arrives before
        # the previous search hint is erased in a split PTY read.
        self.expect("Uses your selected indexers.")
        self.send("\x1b")
        self.expect("Search or browse")
        self.paste("sample")
        self.expect("Sample a")
        self.send("s\x1b[F\r")
        self.expect("Name ·")
        self.expect("Sample b")
        self.send("c\x1b[B\r")
        self.expect("Movies ·")
        self.expect("Sample a")
        self.send("\r")
        self.expect("Download folder")
        self.assertEqual(self.cli("list"), [])
        self.send("\r")
        self.expect("1 added.")
        self.send("\r")
        self.expect("Paused")
        self.expect("Pause · job #1 succeeded")
        self.send("\r")
        self.expect("Resume · job #1 succeeded")
        self.send("x")
        self.expect("Cancel transfer #1?")
        self.expect("cannot resume")
        self.send("n")
        self.expect("Queued")
        self.assertEqual(self.cli("status", "1")["state"], "queued")
        self.send("w")
        self.expect("External worker mode")
        self.send("xY")
        self.expect("Cancel · job #1 succeeded")
        self.send("dy")
        self.expect("No transfers")
        self.assertEqual(self.cli("list"), [])
        self.quit()

    def test_minimum_window_keyboard_worker_and_recovery(self):
        path = self.downloads / "payload.bin"
        self.cli("download", self.base + "/payload.bin", "--output", path, "--enqueue",
                 "--sha256", hashlib.sha256(BODY).hexdigest())
        self.launch("tui", "--downloads", self.downloads, "--no-motion", rows=16, cols=46)
        self.send("draft\x1bOQ")
        self.expect("Enter Edit")
        self.send("\r")
        self.expect("draft")
        self.send("\x15\x1bOP")
        self.expect("Keyboard guide")
        self.send("\x1b[B" * 10)
        self.expect("Quit list / quit now")
        self.send("\x1b[A" * 10)
        self.expect("Next / previous tab")
        self.send("\x1bOP\t")
        self.expect("Worker idle")
        self.send("\x1b[C")
        self.expect("Only enabled indexers")
        self.send("\x1b[D")
        self.expect("Worker idle")
        self.assertEqual(self.origin.paths, [])
        self.send("W")
        self.expect("Worker running")
        self.wait("active HTTP transfer", self.origin.started.is_set)
        self.send("\x03")
        self.wait("Ctrl+C exit", lambda: self.child.poll() is not None)
        row, = self.cli("list")
        self.assertEqual((row["state"], row["active"]), ("queued", False))
        self.origin.release.set()
        self.assertEqual(self.cli("run")["complete"], 1)
        self.assertEqual(path.read_bytes(), BODY)
        self.assertEqual(self.cli("verify", "1"), {"verified": 1})

    def test_http_pause_resume_verify(self):
        self.launch("tui", "--downloads", self.downloads, "--no-motion")
        self.paste(self.base + "/payload.bin")
        self.expect("SHA-256 unset")
        self.send("\x13")
        self.expect("64 hexadecimal digits")
        self.paste(hashlib.sha256(BODY).hexdigest())
        self.expect("SHA-256 set")
        self.assertEqual(self.origin.paths, [])
        self.send("\r")
        self.expect("1 added.")
        self.wait("HTTP body", self.origin.started.is_set)
        self.send("p")
        self.expect("Paused")
        self.expect("Pause · job #1 succeeded")
        self.wait("pause drained", lambda: not self.cli("list")[0]["active"])
        self.assertEqual(self.cli("list")[0]["state"], "paused")
        self.origin.release.set()
        self.send("r")
        self.expect("Complete")
        job, = self.cli("list")
        self.assertEqual((job["state"], job["protocol"]), ("complete", "http"))
        self.assertEqual((self.downloads / "payload.bin").read_bytes(), BODY)
        self.send("v")
        self.expect("Verify · job #1 succeeded")
        self.quit()
        self.assertEqual(self.cli("verify", "1"), {"verified": 1})


if __name__ == "__main__":
    unittest.main(verbosity=2)
