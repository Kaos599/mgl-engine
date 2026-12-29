# HTTP beyond 4 GiB

Run from the workspace root on a trusted volume with at least 9 GiB free. Build with `cargo build --locked -p mgl-cli`. The loopback fixture uses a private temporary directory, writes 4,097 MiB of repeated data from memory and verifies the whole file twice. The command below shows the default Cargo output path. The recorded run used a separate CARGO_TARGET_DIR and TMPDIR on the same Linux host.

```sh
PYTHONPATH=benchmarks/http python3 - target/debug/maglev <<'PYTHON'
import hashlib, http.server, json, os, pathlib, shutil, subprocess, sys, tempfile, threading, time
from pair import CHUNK, Origin

binary = pathlib.Path(sys.argv[1]).resolve()
size = 4097 * len(CHUNK)
assert shutil.disk_usage(tempfile.gettempdir()).free > size * 2
expected = hashlib.sha256()
for _ in range(4097):
    expected.update(CHUNK)

class Logged(Origin):
    def do_GET(self):
        self.server.ranges.append(self.headers.get("Range"))
        super().do_GET()

with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1",0), Logged) as server:
    server.size, server.body_at, server.ranges = size, None, []
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        cmd = [str(binary), "--state-dir", "queue", "--json"]
        before = time.monotonic()
        output = subprocess.check_output(cmd + ["download", f"http://127.0.0.1:{server.server_port}/file",
                "-o","large.bin","--sha256",expected.hexdigest(),"--segments","4"],cwd=tmp,timeout=1800)
        elapsed = time.monotonic()-before
        job = json.loads(output)
        assert job["state"] == "complete" and job["total"] == size, job
        assert (pathlib.Path(tmp)/"large.bin").stat().st_size == size
        start = time.monotonic()
        result = subprocess.check_output(cmd+["verify",str(job["id"])],cwd=tmp,timeout=1800)
        assert json.loads(result)["verified"] == job["id"]
        print(json.dumps(dict(bytes=size, sha256=expected.hexdigest(), download_seconds=elapsed,
                              verify_seconds=time.monotonic()-start, requests=server.ranges),indent=2))
    finally:
        server.shutdown()
PYTHON
```

The one-byte range probe, segment requests and any dynamic reassignment appear in the JSON. Transfer time includes the initial digest check. Verification time includes a new process reopening the queue and checking all bytes without the origin. Treat these as functional test timings on an unoptimized build, unsuitable for release throughput comparisons.
