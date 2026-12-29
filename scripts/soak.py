"""Run a persistent CLI worker through repeated policy holds and cancellations."""
import argparse
import http.server
import json
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from reliability import BODY, DIGEST, Origin


def exercise(root, server, opts):
    command = [str(opts.binary.resolve()), "--state-dir", str(root / "state"), "--json"]
    url = f"http://127.0.0.1:{server.server_port}/payload"
    worker = subprocess.Popen(command + ["run", "--watch"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    started = time.monotonic()

    def call(*args):
        proc = subprocess.run(command + list(map(str, args)), capture_output=True, timeout=60)
        assert proc.returncode == 0, (args, proc.stdout, proc.stderr)
        return json.loads(proc.stdout)

    def wait(job, state, active):
        deadline = time.monotonic() + 45
        while True:
            row = call("status", job)
            if row["state"] == state and row["active"] == active and (not active or row["downloaded"] > 0):
                return
            assert time.monotonic() < deadline and worker.poll() is None, row
            time.sleep(.1)

    cycles = 0
    dest = root / "payload.bin"
    try:
        while cycles < opts.cycles or time.monotonic() - started < opts.seconds:
            # Block the scheduler before adding each job, then simulate a
            # connectivity change while bytes are arriving.
            call("config", "--offline", "true")
            server.delay = .1
            job = call("download", url, "-o", dest, "--segments", 1, "--sha256", DIGEST, "--enqueue")["id"]
            wait(job, "queued", False)
            call("config", "--offline", "false")
            wait(job, "running", True)
            call("config", "--offline", "true")
            wait(job, "queued", False)
            assert not dest.exists()
            if cycles % 2:
                call("cancel", job)
                wait(job, "cancelled", False)
                assert not dest.exists()
            else:
                server.delay = .001
                call("config", "--offline", "false")
                wait(job, "complete", False)
                assert dest.read_bytes() == BODY
                dest.unlink()
            call("remove",job)
            assert not list(root.glob(".mgl-http-*"))
            assert call("stats")["jobs"] == 0
            cycles += 1
    finally:
        worker.terminate()
        try:
            result = worker.communicate(timeout=45)
        except subprocess.TimeoutExpired:
            worker.kill()
            worker.wait()
            raise
    assert worker.returncode == 130, result
    print(json.dumps(dict(cycles=cycles, seconds=time.monotonic()-started,
                          requests=len(server.ranges), completed=(cycles+1)//2, cancelled=cycles//2)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cycles", type=int, default=2)
    parser.add_argument("--seconds", type=int, default=0)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as origin:
        origin.ranges = []
        threading.Thread(target=origin.serve_forever, daemon=True).start()
        try:
            exercise(Path(tmp), origin, args)
        finally:
            origin.shutdown()
