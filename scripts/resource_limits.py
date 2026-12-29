"""Exercise file size and descriptor exhaustion on Linux with util-linux prlimit.

Run with the standard Rust CLI on a disposable local volume. The descriptor
budget is deliberately small. Other runtimes may need a different --fds
to reach the same checkpoint error. The Rust unit test injects it directly.
"""
import argparse
import http.server
import json
from pathlib import Path
import signal
import subprocess
import tempfile
import threading
import time

from reliability import BODY, DIGEST, Origin


def exercise(binary, server, limit):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        cmd = [str(binary), "--json", "--state-dir", "state"]

        def call(*args):
            return json.loads(subprocess.check_output(cmd + list(args), cwd=tmp, timeout=60))

        url = f"http://127.0.0.1:{server.server_port}/test"
        job = call("download", url, "--segments", "1", "-o", "out.bin",
                   "--sha256", DIGEST, "--enqueue")
        assert job["id"] == 1
        count = len(server.ranges)
        failed = subprocess.run(["prlimit", limit, "--"] + cmd + ["run"],
                                cwd=tmp, timeout=60, capture_output=True)
        state = call("status", "1")
        assert not (root / "out.bin").exists(), (limit, state)
        assert failed.returncode != 0 and b"panicked" not in failed.stderr, failed
        if limit.startswith("--nofile"):
            assert state["error"] == "STORAGE_UNAVAILABLE", state
            assert len(server.ranges) == count
        else:
            assert failed.returncode in (-signal.SIGXFSZ, 1), failed
        if state["state"] == "failed":
            call("resume", "1", "--enqueue")
        start = time.monotonic()
        assert call("run")["complete"] == 1
        assert (root / "out.bin").read_bytes() == BODY
        assert call("verify", "1")["verified"] == 1
        return dict(limit=limit, returncode=failed.returncode, state=state["state"],
                    error=state["error"], recovered_seconds=time.monotonic() - start)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--fds", type=int, default=12)
    args = parser.parse_args()
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as server:
        server.delay, server.ranges = .001, []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            limits = ["--fsize=4194304", f"--nofile={args.fds}"]
            print(json.dumps([exercise(args.binary.resolve(), server, limit)
                              for limit in limits], indent=2))
        finally:
            server.shutdown()
