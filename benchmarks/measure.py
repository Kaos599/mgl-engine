"""Measure Linux CLI idle and transfer resources on the loopback lab."""
import argparse
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from reliability import BODY, DIGEST, Origin


class Timed(Origin):
    def end_headers(self):
        super().end_headers()
        if self.server.first is None:
            self.server.first = time.monotonic()


def trial(binary, state, origin, idle):
    cmd = [binary, "--state-dir", state / "queue", "--json"]
    if idle:
        cmd.extend(["run", "--watch"])
    else:
        cmd.extend(["download", f"http://127.0.0.1:{origin.server_port}/test",
                    "-o", state / "payload", "--sha256", DIGEST])
    origin.first = None
    before = time.monotonic()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    rss, read, write = 0, 0, 0
    base = Path("/proc") / str(proc.pid)
    try:
        while proc.poll() is None:
            with open(base / "status") as f:
                for line in f:
                    if line.startswith("VmHWM:"):
                        rss = max(rss, int(line.split()[1]))
            with open(base / "io") as f:
                io = {k: int(v) for k, v in (line.split(":") for line in f)}
            read = max(read, io["read_bytes"])
            write = max(write, io["write_bytes"])
            elapsed = time.monotonic() - before
            if idle and elapsed > 3:
                proc.terminate()
                break
            if elapsed > 90:
                proc.kill()
                raise TimeoutError()
            time.sleep(.01)
    except (ProcessLookupError, FileNotFoundError):
        pass
    stdout, stderr = proc.communicate(timeout=10)
    elapsed = time.monotonic() - before
    assert proc.returncode == (130 if idle else 0), (stdout, stderr)
    if not idle:
        assert (state / "payload").read_bytes() == BODY
    result = dict(elapsed_s=elapsed, rss_kib=rss, read_bytes=read, write_bytes=write)
    if not idle:
        result.update(mib_s=len(BODY)/1048576/elapsed, headers_s=origin.first-before)
    return result


def measure(binary, idle):
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Timed) as origin:
        origin.delay = 0
        origin.ranges = []
        threading.Thread(target=origin.serve_forever, daemon=True).start()
        before = os.times()
        try:
            result = trial(binary, Path(tmp), origin, idle)
            after = os.times()
            result.update(cpu_s=after.children_user+after.children_system-before.children_user-before.children_system)
            return result
        finally:
            origin.shutdown()


def run():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("binary", type=Path)
    args.add_argument("--baseline", type=Path)
    args.add_argument("--rounds", type=int, default=3)
    opts = args.parse_args()
    result = dict(binary_bytes=opts.binary.stat().st_size, idle=measure(opts.binary, True),
                  trials=[measure(opts.binary, False) for _ in range(opts.rounds)])
    print(json.dumps(result, indent=2), flush=True)
    if opts.baseline:
        from statistics import median
        old = json.loads(opts.baseline.read_text())
        changes = ["binary size"] if result["binary_bytes"] > old["binary_bytes"] * 1.05 else []
        for key in ["elapsed_s", "headers_s", "rss_kib", "cpu_s", "write_bytes"]:
            if median(t[key] for t in result["trials"]) > median(t[key] for t in old["trials"]) * 1.05:
                changes.append(key)
        if changes:
            raise SystemExit("Investigate >5% regression in " + ", ".join(changes))


if __name__ == "__main__":
    run()
