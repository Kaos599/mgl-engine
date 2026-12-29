"""No engine imports. Serve deterministic independent source bytes on loopback."""
import hashlib
import http.server
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading

body = hashlib.shake_256(b"external mgl-http qualification v1").digest(16 * 1024**2 + 101)
digest = hashlib.sha256(body).hexdigest()
ranges = []
lock = threading.Lock()


class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path != "/fixture.bin":
            return self.send_error(404)
        match = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        if not match:
            return self.send_error(400)
        start = int(match[1])
        end = int(match[2]) if match[2] else len(body) - 1
        if not 0 <= start <= end < len(body):
            return self.send_error(416)
        with lock:
            ranges.append((start, end))
        self.send_response(206)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("Content-Range", f"bytes {start}-{end}/{len(body)}")
        self.send_header("ETag", '"qualification-v1"')
        self.end_headers()
        self.wfile.write(memoryview(body)[start:end + 1])


def exercise(exe):
    ranges.clear()
    with tempfile.TemporaryDirectory() as td, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/fixture.bin"
            out = Path(td).resolve() / "external.bin"
            env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}
            subprocess.run([exe, url, out, digest], env=env, check=True, timeout=45)
            actual = out.read_bytes()
            assert actual == body
            print(f"Exact byte comparison passed, {len(actual):,} bytes, SHA-256 {hashlib.sha256(actual).hexdigest()}")
        finally:
            server.shutdown()
            thread.join()
    print("Probe and sorted body ranges", ranges[:1] + sorted(ranges[1:]))
    assert ranges[0] == (0, 0) and len(ranges) > 2
    expected = 0
    for start, end in sorted(ranges[1:]):
        assert start == expected
        expected = end + 1
    assert expected == len(body)
    print("PASS, contiguous segmented transfer")
