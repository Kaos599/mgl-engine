"""Compare an unmodified Maglev v1.8 transfer loop with mgl-http."""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
import pathlib
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASE = "de80a1dcf3865e2352f253a4783e006f95d6b5ea"
CHUNK = bytes(range(256)) * 4096


class Origin(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        n = self.server.size
        requested = self.headers.get("Range")
        if requested:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
            assert match
            lo, hi = int(match[1]), int(match[2] or n - 1)
            assert 0 <= lo <= hi < n
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {lo}-{hi}/{n}")
        else:
            lo, hi = 0, n - 1
            self.send_response(200)
        self.send_header("Content-Length", str(hi - lo + 1))
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("ETag", '"fixture"')
        self.end_headers()
        if hi > lo and self.server.body_at is None:
            self.server.body_at = time.monotonic_ns()
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            while lo <= hi:
                pos = lo % len(CHUNK)
                block = CHUNK[pos:pos + min(hi - lo + 1, len(CHUNK))]
                self.wfile.write(block)
                lo += len(block)

    def log_message(self, *args):
        pass


def prepare(path, source, profile):
    # Git archive excludes uncommitted edits and performs no network requests.
    data = subprocess.check_output(["git", "-C", str(source), "archive", BASE, "native/maglev-core"])
    subprocess.run(["tar", "xf", "-", "-C", str(path)], input=data, check=True)
    core = path / "native/maglev-core"
    m = core / "src/http_dl/driver/manager.rs"
    assert m.read_text().count("pub(super) fn build(") == 1
    m.write_text(m.read_text().replace("pub(super) fn build(", "pub fn build("))
    cargo = core / "Cargo.toml"
    cargo.write_text(cargo.read_text().replace('crate-type = ["cdylib", "rlib"]', 'crate-type = ["rlib"]')
                     + '\n[dependencies.mgl-http]\npath = ' + json.dumps(str(ROOT / "crates/mgl-http"))
                     + '\nfeatures = ["hls", "dash"]\n\n[profile.dev]\ndebug = 0\n[workspace]\n')
    (core / "src/bin").mkdir(exist_ok=True)
    shutil.copy(ROOT / "benchmarks/http/driver.rs", core / "src/bin/pair.rs")
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", core / "target")).absolute()
    subprocess.run(["cargo", "build", "--profile", profile, "--manifest-path", str(cargo),
                    "--no-default-features", "--bin", "pair", "--target-dir", str(target)], check=True)
    return target / ("debug" if profile == "dev" else profile) / "pair"


def measure(binary, server, engine, out, segments):
    """Measure the driver from add to shutdown, and OS usage of its process."""
    cmd = [binary, engine, f"http://127.0.0.1:{server.server_port}/file", out, str(segments)]
    server.body_at = None
    start = time.monotonic_ns()
    with tempfile.TemporaryFile() as capture, subprocess.Popen(cmd, stdout=capture) as proc:
        timer = threading.Timer(120, proc.kill)
        timer.start()
        try:
            _, status, usage = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
        finally:
            timer.cancel()
        if proc.returncode:
            raise subprocess.CalledProcessError(proc.returncode, cmd)
        capture.seek(0)
        ns = int(capture.read())
    return {
        "seconds": ns / 1e9,
        "cpu_seconds": usage.ru_utime + usage.ru_stime,
        "maxrss": usage.ru_maxrss,
        "read_blocks": usage.ru_inblock,
        "write_blocks": usage.ru_oublock,
        "process_to_body_response_ms": (server.body_at - start) / 1e6,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=pathlib.Path, help="local Maglev checkout containing the v1.8 commit")
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--mib", type=int, default=64)
    parser.add_argument("--segments", type=int, default=4)
    parser.add_argument("--profile", choices=["dev", "release"], default="release")
    parser.add_argument("--binary", type=pathlib.Path, help="reuse a paired executable built by this script")
    parser.add_argument("--control", action="store_true", help="use the baseline for both series to quantify noise")
    args = parser.parse_args()
    if args.pairs < 1 or args.mib < 1 or not 1 <= args.segments <= 32:
        parser.error("use positive pairs and MiB, and 1 to 32 segments")
    expected = hashlib.sha256()
    for _ in range(args.mib):
        expected.update(CHUNK)
    candidate = "maglev_again" if args.control else "mgl"
    values = {"maglev": [], candidate: []}
    runs = {"maglev": [], candidate: []}
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as server:
        binary = args.binary or prepare(pathlib.Path(tmp), args.source, args.profile)
        server.size = args.mib * len(CHUNK)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        cpu = pathlib.Path("/sys/fs/cgroup/cpu.stat")

        def counters():
            if not cpu.exists():
                return {}
            return {k: int(v) for k, v in (s.split() for s in cpu.read_text().splitlines())}

        initial = counters()
        start = time.monotonic()
        for i in range(args.pairs + 1):
            for engine in (list(values) if i % 2 == 0 else reversed(values)):
                with tempfile.TemporaryDirectory(dir=tmp) as out:
                    result = measure(binary, server, "maglev" if args.control else engine, out, args.segments)
                    with open(pathlib.Path(out) / "result.bin", "rb") as artifact:
                        if hashlib.file_digest(artifact, "sha256").digest() != expected.digest():
                            raise RuntimeError(f"{engine} returned wrong contents")
                    if i:
                        values[engine].append(args.mib / result["seconds"])
                        runs[engine].append(result)
        elapsed = time.monotonic() - start
        cgroup = {k: v - initial[k] for k, v in counters().items() if k in initial}
        server.shutdown()
    medians = {k: statistics.median(v) for k, v in values.items()}
    print(json.dumps({"baseline": BASE, "os": platform.platform(), "cpu_count": os.cpu_count(),
                      "affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
                      "elapsed_with_warmup_seconds": elapsed, "cgroup": cgroup,
                      "rustc": subprocess.check_output(["rustc", "-V"], text=True).strip(),
                      "profile": args.profile, "MiB": args.mib, "segments": args.segments,
                      "MiB_per_second": values, "median": medians, "runs": runs,
                      "change_percent": 100 * (medians[candidate] / medians["maglev"] - 1)}, indent=2))


if __name__ == "__main__":
    main()
