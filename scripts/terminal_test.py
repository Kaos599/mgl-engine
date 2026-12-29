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

    def launch(self, *args):
        self.master, slave = pty.openpty()
        self.addCleanup(os.close, self.master)
        self.addCleanup(os.close, slave)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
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
