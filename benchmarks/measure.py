"""Measure Linux CLI idle and transfer resources on the loopback lab."""
import argparse
import http.server
import json
import os
import signal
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
    # wait4 captures the final totals even when procfs disappears at exit.
    # Linux reports block operations in units of 512 bytes.
    # A forked child can inherit its Python launcher's high-water mark in
    # wait4. Sample VmHWM after exec and retain the raw value for comparison.
    high_water = 0
    status_file = Path("/proc") / str(proc.pid) / "status"
    signalled = False
    while True:
        pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
        if pid:
            proc.returncode = os.waitstatus_to_exitcode(status)
            break
        elapsed = time.monotonic() - before
        if idle and elapsed > 3 and not signalled:
            os.kill(proc.pid, signal.SIGTERM)
            signalled = True
        if elapsed > (15 if idle else 90):
            proc.kill()
            proc.wait()
            raise TimeoutError()
        try:
            for line in status_file.read_text().splitlines():
                if line.startswith("VmHWM:"):
                    high_water = max(high_water, int(line.split()[1]))
                    break
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            pass
        time.sleep(.002 if not idle else .05)
    stdout, stderr = proc.communicate(timeout=10)
    elapsed = time.monotonic() - before
    assert proc.returncode == (130 if idle else 0), (stdout, stderr)
    if not idle:
        assert (state / "payload").read_bytes() == BODY
    result = dict(elapsed_s=elapsed, rss_kib=high_water or usage.ru_maxrss,
                  wait4_rss_kib=usage.ru_maxrss,
                  read_bytes=usage.ru_inblock*512, write_bytes=usage.ru_oublock*512,
                  cpu_s=usage.ru_utime+usage.ru_stime)
    if not idle:
        result.update(mib_s=len(BODY)/1048576/elapsed, headers_s=origin.first-before)
    return result


def measure(binary, idle):
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Timed) as origin:
        origin.delay = 0
        origin.ranges = []
        threading.Thread(target=origin.serve_forever, daemon=True).start()
        try:
            return trial(binary, Path(tmp), origin, idle)
        finally:
            origin.shutdown()


def run():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("binary", type=Path)
    group = args.add_mutually_exclusive_group()
    group.add_argument("--baseline", type=Path)
    group.add_argument("--compare", type=Path, help="alternate with a reference executable")
    args.add_argument("--rounds", type=int, default=3)
    opts = args.parse_args()
    if opts.compare:
        bins = {"base":opts.compare, "candidate":opts.binary}
        results = {k:dict(binary_bytes=v.stat().st_size, idle=measure(v,True), trials=[]) for k,v in bins.items()}
        for n in range(opts.rounds):
            for key in (list(bins) if n % 2 == 0 else reversed(bins)):
                results[key]["trials"].append(measure(bins[key],False))
        print(json.dumps(results, indent=2), flush=True)
        if results["candidate"]["binary_bytes"] > results["base"]["binary_bytes"] * 1.05:
            raise SystemExit("Investigate >5% binary size growth")
        return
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
