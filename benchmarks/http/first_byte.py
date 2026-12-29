"""Linux probe latency on the local paired fixture, using strace syscall timings."""
import argparse
import hashlib
import http.server
import json
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import threading

from pair import BASE, CHUNK, Origin


def trial(binary, engine, server):
    with tempfile.TemporaryDirectory() as tmp:
        trace = Path(tmp) / "probe.trace"
        cmd = ["strace", "-f", "-o", str(trace), "-ttt", "-T", "-s", "20",
               "-e", "trace=sendto,recvfrom,sendmsg,recvmsg,read,write,readv,writev",
               str(binary), engine, f"http://127.0.0.1:{server.server_port}/file", tmp, "1"]
        subprocess.run(cmd, check=True, timeout=90, stdout=subprocess.DEVNULL)
        assert (Path(tmp) / "result.bin").read_bytes() == CHUNK
        start = None
        for line in trace.read_text().splitlines():
            stamp = re.search(r"(\d{10}\.\d+) ", line)
            if not stamp:
                continue
            if start is None and '"GET /file HTTP/' in line:
                start = float(stamp[1])
            if start and '"HTTP/1.0 206' in line:
                duration = re.search(r"<([\d.]+)>$", line)
                if duration:
                    return round((float(stamp[1]) + float(duration[1]) - start)*1e6)
        raise RuntimeError("could not identify the probe request and first response read")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--pairs", type=int, default=12)
    opts = parser.parse_args()
    samples = {"maglev": [], "mgl": []}
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin) as server:
        server.size = len(CHUNK)
        server.body_at = None
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for n in range(opts.pairs + 1):
                for name in (list(samples) if n % 2 else reversed(samples)):
                    us = trial(opts.binary, name, server)
                    if n:
                        samples[name].append(us)
        finally:
            server.shutdown()
    print(json.dumps(dict(maglev=BASE, binary_sha256=hashlib.sha256(opts.binary.read_bytes()).hexdigest(),
                          request_to_first_read_us=samples,
                          median_us={k:statistics.median(v) for k,v in samples.items()}), indent=2))
