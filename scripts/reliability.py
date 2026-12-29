"""Black-box CLI crash and recovery lab. No external network or user files."""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import tempfile
import threading
import time

BODY = bytes(range(256)) * 65536
DIGEST = hashlib.sha256(BODY).hexdigest()


class Origin(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        request = self.headers.get("Range")
        start, end = 0, len(BODY) - 1
        if request:
            m = re.fullmatch(r"bytes=(\d+)-(\d*)", request)
            start, end = int(m[1]), int(m[2] or end)
            end = min(end, len(BODY) - 1)
        self.server.ranges.append((start, end))
        self.send_response(206 if request else 200)
        self.send_header("ETag", '"fixed-v1"')
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end + 1 - start))
        if request:
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(BODY)}")
        self.end_headers()
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            for offset in range(start, end + 1, 65536):
                self.wfile.write(BODY[offset:min(offset + 65536, end + 1)])
                time.sleep(self.server.delay)


def run(binary, directory, server, rounds):
    base = [binary, "--json", "--state-dir", str(directory / "state")]
    url = f"http://127.0.0.1:{server.server_port}/file?private_token=never_print"

    def call(*args, expected=0):
        p = subprocess.run(base + list(map(str, args)), capture_output=True, timeout=90)
        assert p.returncode == expected, (args, p.returncode, p.stdout, p.stderr)
        assert b"never_print" not in p.stdout + p.stderr
        return json.loads(p.stdout)

    def await_progress(job, process):
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            row = call("status", job)
            if row["active"] and row["downloaded"] > 0:
                return
            assert process.poll() is None, (row, process.communicate())
            time.sleep(.05)
        raise AssertionError("worker did not checkpoint progress")

    output = directory / "payload"
    row = call("download", url, "-o", output, "--segments", 2, "--sha256", DIGEST, "--enqueue")
    job = row["id"]
    assert row["state"] == "queued"
    call("pause", job)
    assert call("run")["active"] == 0
    call("resume", job, "--enqueue")
    proc = subprocess.Popen(base + ["run"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        await_progress(job, proc)
        assert call("run", expected=4)["error"] == "busy"
        call("pause", job)
        assert proc.wait(30) == 0
        assert not output.exists() and call("status", job)["state"] == "paused"
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

    call("resume", job, "--enqueue")
    for _ in range(rounds):
        proc = subprocess.Popen(base + ["run"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            await_progress(job, proc)
            time.sleep(.12)
        finally:
            proc.kill()
            proc.wait()
        assert not output.exists()
        assert call("status", job)["active"]
    server.delay = 0
    start = time.monotonic()
    assert call("run")["complete"] == 1
    elapsed = time.monotonic() - start
    assert output.read_bytes() == BODY
    assert call("verify", job) == {"verified": job}
    with output.open("r+b") as f:
        f.write(b"damage")
    assert call("verify", job, expected=1)["error"] == "integrity"
    call("remove", job)
    assert output.exists()
    assert call("list") == []
    collision = call("download", url, "-o", output, expected=1)
    assert collision["state"] == "failed" and output.read_bytes().startswith(b"damage")
    call("remove", collision["id"])
    bad = directory / "bad"
    row = call("download", url, "-o", bad, "--sha256", "0"*64, expected=1)
    assert row["error"] == "integrity" and not bad.exists(), row
    call("cancel", row["id"])
    call("remove", row["id"])
    assert call("stats")["jobs"] == 0
    assert not list(directory.glob(".mgl-http-*"))
    # Force a real SQLite commit refusal on a disposable copy of the queue.
    db = directory / "state" / "queue.sqlite3"
    with sqlite3.connect(db) as c:
        assert c.execute("pragma integrity_check").fetchone()[0] == "ok"
    if os.name == "posix" and os.getuid() != 0:
        db.chmod(0o400)
        try:
            call("config", "--parallelism", 3, expected=1)
        finally:
            db.chmod(0o600)
        assert call("config")["parallelism"] == 2
    print(json.dumps(dict(bytes=len(BODY), kills=rounds, requests=len(server.ranges),
                          recovery_to_completion_s=elapsed, sha256=DIGEST)))


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("binary", type=Path)
    args.add_argument("--rounds", type=int, default=1)
    opts = args.parse_args()
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as origin:
        origin.ranges = []
        origin.delay = 0.025
        threading.Thread(target=origin.serve_forever, daemon=True).start()
        try:
            run(str(opts.binary.resolve()), Path(tmp), origin, opts.rounds)
        finally:
            origin.shutdown()
